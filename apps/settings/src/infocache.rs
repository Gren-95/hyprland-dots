//! A small on-disk cache for facts that are slow to gather and rarely change
//! (hardware, package counts): ~/.cache/dots-settings/<name>.json holds the
//! value with the key it was made for, and a different key makes it again.

use std::path::PathBuf;
use std::time::UNIX_EPOCH;

use serde_json::{Value as Json, json};

fn path(name: &str) -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::store::home().join(".cache"));
    base.join("dots-settings").join(format!("{name}.json"))
}

/// The value saved under `name` for `key`, if any.
fn saved(name: &str, key: &str) -> Option<Json> {
    let saved: Json = serde_json::from_str(&std::fs::read_to_string(path(name)).ok()?).ok()?;
    (saved["key"] == key).then(|| saved["value"].clone())
}

fn save(name: &str, key: &str, value: &Json) {
    let file = path(name);
    if let Some(dir) = file.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&file, json!({"key": key, "value": value}).to_string());
}

/// The value cached under `name` when it was made for `key`; otherwise
/// `make()`, saved for next time.
pub fn cached(name: &str, key: &str, make: impl FnOnce() -> Json) -> Json {
    if let Some(value) = saved(name, key) {
        return value;
    }
    let value = make();
    save(name, key, &value);
    value
}

/// `cached` for a value that can fail to be made: a failure is not saved,
/// so the next call tries again.
pub fn cached_ok(name: &str, key: &str, make: impl FnOnce() -> Result<Json, String>) -> Result<Json, String> {
    if let Some(value) = saved(name, key) {
        return Ok(value);
    }
    let value = make()?;
    save(name, key, &value);
    Ok(value)
}

/// When each path last changed, as one key: nanoseconds, "-" for a path
/// that is not there.
pub fn mtimes_key(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| {
            std::fs::metadata(p)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                .map_or("-".to_string(), |d| d.as_nanos().to_string())
        })
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn makes_again_only_for_a_new_key() {
        let dir = std::env::temp_dir().join(format!("dots-settings-cache-{}", std::process::id()));
        // SAFETY: tests in this module are the only ones reading XDG_CACHE_HOME.
        unsafe { std::env::set_var("XDG_CACHE_HOME", &dir) };
        assert_eq!(cached("t", "a", || json!(1)), json!(1));
        assert_eq!(cached("t", "a", || json!(2)), json!(1));
        assert_eq!(cached("t", "b", || json!(3)), json!(3));
        assert_eq!(cached_ok("u", "a", || Err("busy".into())), Err("busy".to_string()));
        assert_eq!(cached_ok("u", "a", || Ok(json!(4))), Ok(json!(4)));
        assert_eq!(cached_ok("u", "a", || Ok(json!(5))), Ok(json!(4)));
        let _ = std::fs::remove_dir_all(dir);
        assert_eq!(mtimes_key(&[PathBuf::from("/nonexistent/x")]), "-");
    }
}

//! "This run has locked the session": a file lock-screen.sh checks after
//! dots-lock exits. A run that dies before its lock surface ever drew is a
//! failed start (the session is NOT locked), not a crash while locked.

use std::path::{Path, PathBuf};

const NAME: &str = "dots-lock.locked";

fn path_in(runtime_dir: Option<std::ffi::OsString>) -> Option<PathBuf> {
    runtime_dir.map(|dir| PathBuf::from(dir).join(NAME))
}

/// `$XDG_RUNTIME_DIR/dots-lock.locked`; lock-screen.sh uses the same path.
pub fn path() -> Option<PathBuf> {
    path_in(std::env::var_os("XDG_RUNTIME_DIR"))
}

pub fn write(path: &Path) {
    if let Err(error) = std::fs::write(path, b"") {
        eprintln!("dots-lock: could not write {}: {error}", path.display());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_creates_the_file() {
        let path = std::env::temp_dir().join(format!("dots-lock-test-{}-marker", std::process::id()));
        let _ = std::fs::remove_file(&path);
        write(&path);
        assert!(path.exists());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn path_is_in_the_runtime_dir() {
        assert_eq!(
            path_in(Some("/run/user/1000".into())),
            Some(std::path::PathBuf::from("/run/user/1000/dots-lock.locked"))
        );
        assert_eq!(path_in(None), None);
    }
}

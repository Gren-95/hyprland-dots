//! Where the edited picture goes: the clipboard (wl-copy) and the screenshot folder.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

/// The settings store file that holds the screenshot folder (Screenshots & recording).
const FOLDER_SETTING: &str = ".config/quickshell/settings/shot-dir";
const DEFAULT_FOLDER: &str = "Pictures/Screenshots";

pub fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
}

/// The screenshot folder, read as lib/settings.sh's setting_dir does: `~` is the home folder, and anything that is not
/// an absolute path is the default.
pub fn folder(home: &Path, setting: Option<&str>) -> PathBuf {
    let expanded = setting.map(|value| match value.strip_prefix('~') {
        Some(rest) => format!("{}{rest}", home.display()),
        None => value.to_owned(),
    });
    match expanded {
        Some(dir) if dir.starts_with('/') => PathBuf::from(dir),
        _ => home.join(DEFAULT_FOLDER),
    }
}

/// `<original name>-edited.png`, with `-<n>` from the second try on.
pub fn file_name(original: &Path, attempt: u32) -> String {
    let stem = original
        .file_stem()
        .map_or_else(|| "screenshot".into(), |stem| stem.to_string_lossy());
    match attempt {
        0 | 1 => format!("{stem}-edited.png"),
        n => format!("{stem}-edited-{n}.png"),
    }
}

/// The first name in `dir` that no file has yet.
pub fn free_path(dir: &Path, original: &Path) -> PathBuf {
    (1..)
        .map(|attempt| dir.join(file_name(original, attempt)))
        .find(|path| !path.exists())
        .expect("a free name")
}

/// Writes the PNG into the screenshot folder; the path it was saved to.
pub fn save(png: &[u8], original: &Path) -> Result<PathBuf, String> {
    let home = home();
    let setting = std::fs::read_to_string(home.join(FOLDER_SETTING)).ok();
    let setting = setting
        .as_deref()
        .and_then(|text| text.lines().next())
        .filter(|line| !line.is_empty());
    let dir = folder(&home, setting);
    std::fs::create_dir_all(&dir).map_err(|error| format!("Could not create {}: {error}", dir.display()))?;
    let path = free_path(&dir, original);
    std::fs::write(&path, png).map_err(|error| format!("Could not save {}: {error}", path.display()))?;
    Ok(path)
}

/// Puts the PNG on the clipboard. wl-copy stays in the background to serve it.
pub fn copy(png: &[u8]) -> Result<(), String> {
    let mut child = Command::new("wl-copy")
        .args(["--type", "image/png"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| format!("Could not run wl-copy: {error}"))?;
    let written = child.stdin.take().map(|mut stdin| stdin.write_all(png));
    let status = child.wait().map_err(|error| format!("wl-copy failed: {error}"))?;
    match written {
        Some(Ok(())) if status.success() => Ok(()),
        _ => Err("Could not copy the picture".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_folder_is_the_screenshot_setting() {
        let home = Path::new("/h");
        assert_eq!(folder(home, None), PathBuf::from("/h/Pictures/Screenshots"));
        assert_eq!(folder(home, Some("~/Shots")), PathBuf::from("/h/Shots"));
        assert_eq!(folder(home, Some("/data/shots")), PathBuf::from("/data/shots"));
        assert_eq!(folder(home, Some("relative")), PathBuf::from("/h/Pictures/Screenshots"));
    }

    #[test]
    fn the_name_keeps_the_original_and_says_edited() {
        assert_eq!(
            file_name(Path::new("/x/20261208-191400.png"), 1),
            "20261208-191400-edited.png"
        );
        assert_eq!(
            file_name(Path::new("/x/20261208-191400.jpg"), 2),
            "20261208-191400-edited-2.png"
        );
        assert_eq!(file_name(Path::new("/x/shot"), 1), "shot-edited.png");
    }

    #[test]
    fn an_existing_file_is_not_overwritten() {
        let dir = std::env::temp_dir().join(format!("annotate-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a-edited.png"), b"x").unwrap();
        assert_eq!(free_path(&dir, Path::new("/x/a.png")), dir.join("a-edited-2.png"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

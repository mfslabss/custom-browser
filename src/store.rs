//! Small local files for the browser's own data: bookmarks and history.
//!
//! Each kind of data is one JSON file in the data folder (`data/` next to where the browser
//! is started, or the folder named by `CUSTOM_BROWSER_DATA`). Files are read once at start
//! and written back when something changes. There is no database and no background service.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::Serialize;
use serde::de::DeserializeOwned;

/// Environment variable that points at a different data folder.
pub const DIR_ENV: &str = "CUSTOM_BROWSER_DATA";
/// Where the data folder is when [`DIR_ENV`] is not set.
pub const DEFAULT_DIR: &str = "data";

/// How long to wait after a change before writing, so a burst of changes (a page that
/// sets its title several times, or opening a few pages quickly) writes the file once.
pub const SAVE_AFTER: Duration = Duration::from_secs(2);

pub fn data_dir() -> PathBuf {
    std::env::var_os(DIR_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_DIR))
}

/// Seconds since 1 January 1970 (UTC), the time format stored in the files.
pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Read a data file. A missing file is an empty list (`T::default()`). A file that cannot
/// be read as JSON is moved aside to `<name>.broken` so the next save does not overwrite
/// it, and the error says so.
pub fn load<T: DeserializeOwned + Default>(path: &Path) -> (T, Option<String>) {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return (T::default(), None),
        Err(err) => {
            return (
                T::default(),
                Some(format!("cannot read {}: {err}", path.display())),
            );
        }
    };
    match serde_json::from_str(&text) {
        Ok(value) => (value, None),
        Err(err) => {
            let backup = path.with_extension("json.broken");
            let moved = std::fs::rename(path, &backup).is_ok();
            let note = if moved {
                format!(
                    "; it was moved to {} and a new one started",
                    backup.display()
                )
            } else {
                String::new()
            };
            (
                T::default(),
                Some(format!("{} is not valid: {err}{note}", path.display())),
            )
        }
    }
}

/// Write `text` to `path`, through a temporary file so a crash never leaves half a file.
pub fn write(path: &Path, text: &str) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot save {}: {e}", path.display());
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let temp = path.with_extension("json.saving");
    std::fs::write(&temp, text).map_err(fail)?;
    if std::fs::rename(&temp, path).is_err() {
        // Windows can refuse the move while another program has the file open; write it
        // in place instead.
        let _ = std::fs::remove_file(&temp);
        std::fs::write(path, text).map_err(fail)?;
    }
    Ok(())
}

/// Write a value as pretty JSON.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let text = serde_json::to_string_pretty(value).map_err(|e| e.to_string())? + "\n";
    write(path, &text)
}

/// Remembers that something changed and when it should be written.
#[derive(Debug, Default)]
pub struct SaveTimer {
    due: Option<Instant>,
}

impl SaveTimer {
    /// Something changed: write it [`SAVE_AFTER`] from now (unless a write is already due
    /// sooner, so a steady stream of changes still gets written).
    pub fn changed(&mut self) {
        self.due.get_or_insert_with(|| Instant::now() + SAVE_AFTER);
    }

    /// When the write is due, if there is anything to write.
    pub fn due(&self) -> Option<Instant> {
        self.due
    }

    /// The file was written (or the write was given up on).
    pub fn done(&mut self) {
        self.due = None;
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;

    /// A new empty folder for one test.
    pub fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "custom-browser-test-{}-{name}-{}",
            std::process::id(),
            now()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn missing_file_is_empty() {
        let dir = temp_dir("missing");
        let (list, err): (Vec<u32>, _) = load(&dir.join("nothing.json"));
        assert!(list.is_empty());
        assert_eq!(err, None);
    }

    #[test]
    fn broken_file_is_kept_aside() {
        let dir = temp_dir("broken");
        let path = dir.join("list.json");
        std::fs::write(&path, "{ not json").unwrap();
        let (list, err): (Vec<u32>, _) = load(&path);
        assert!(list.is_empty());
        assert!(err.unwrap().contains("moved"));
        assert!(!path.exists());
        assert!(dir.join("list.json.broken").exists());
    }

    #[test]
    fn write_then_load() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("sub").join("list.json");
        write_json(&path, &vec![1u32, 2, 3]).unwrap();
        let (list, err): (Vec<u32>, _) = load(&path);
        assert_eq!(list, vec![1, 2, 3]);
        assert_eq!(err, None);
    }
}

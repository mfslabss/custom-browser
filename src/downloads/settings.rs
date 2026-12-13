//! The downloads settings file (`settings/downloads.json`): where files are saved.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// Environment variable that points at a different settings file.
pub const PATH_ENV: &str = "CUSTOM_BROWSER_DOWNLOAD_SETTINGS";
const DEFAULT_PATH: &str = "settings/downloads.json";
/// Environment variable that overrides the folder (used by tests).
pub const FOLDER_ENV: &str = "CUSTOM_BROWSER_DOWNLOADS";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Where downloads are saved. Empty means the system's Downloads folder.
    pub folder: String,
}

impl Settings {
    /// The folder downloads go to.
    pub fn folder(&self) -> PathBuf {
        if let Some(folder) = std::env::var_os(FOLDER_ENV) {
            return PathBuf::from(folder);
        }
        let folder = self.folder.trim();
        if folder.is_empty() {
            system_downloads()
        } else if let Some(rest) = folder.strip_prefix("~/").or(folder.strip_prefix("~\\")) {
            home().map_or_else(|| PathBuf::from(folder), |h| h.join(rest))
        } else {
            PathBuf::from(folder)
        }
    }
}

pub fn path() -> PathBuf {
    std::env::var_os(PATH_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_PATH))
}

/// The settings from the file, or the defaults. The second value is a problem to show.
pub fn load(path: &Path) -> (Settings, Option<String>) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (Settings::default(), None);
    };
    match serde_json::from_str(&text) {
        Ok(settings) => (settings, None),
        Err(err) => (
            Settings::default(),
            Some(format!(
                "{} is not valid ({err}), so the defaults are used",
                path.display()
            )),
        ),
    }
}

pub fn save(path: &Path, settings: &Settings) -> Result<(), String> {
    crate::store::write_json(path, settings)
}

fn home() -> Option<PathBuf> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var_os(var)
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
}

/// The system's Downloads folder: `C:\Users\<you>\Downloads` on Windows,
/// `~/Downloads` on macOS, and on Linux the folder named in `~/.config/user-dirs.dirs`
/// (often translated), else `~/Downloads`.
pub fn system_downloads() -> PathBuf {
    let Some(home) = home() else {
        return PathBuf::from("downloads");
    };
    if cfg!(all(unix, not(target_os = "macos")))
        && let Some(dir) = xdg_download_dir(&home)
    {
        return dir;
    }
    home.join("Downloads")
}

fn xdg_download_dir(home: &Path) -> Option<PathBuf> {
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| home.join(".config"));
    let text = std::fs::read_to_string(config.join("user-dirs.dirs")).ok()?;
    parse_user_dirs(&text, home)
}

fn parse_user_dirs(text: &str, home: &Path) -> Option<PathBuf> {
    let line = text
        .lines()
        .find(|l| l.trim_start().starts_with("XDG_DOWNLOAD_DIR="))?;
    let value = line.split_once('=')?.1.trim().trim_matches('"');
    let path = match value.strip_prefix("$HOME") {
        Some(rest) => home.join(rest.trim_start_matches('/')),
        None => PathBuf::from(value),
    };
    // "$HOME/" alone means the folder is turned off.
    (path != home).then_some(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_dirs() {
        let home = Path::new("/home/me");
        let text = "# comment\nXDG_DESKTOP_DIR=\"$HOME/Desktop\"\nXDG_DOWNLOAD_DIR=\"$HOME/Téléchargements\"\n";
        assert_eq!(
            parse_user_dirs(text, home),
            Some(PathBuf::from("/home/me/Téléchargements"))
        );
        assert_eq!(parse_user_dirs("XDG_DOWNLOAD_DIR=\"$HOME/\"", home), None);
        assert_eq!(parse_user_dirs("", home), None);
    }

    #[test]
    fn shipped_settings_file_is_valid() {
        let text = include_str!("../../settings/downloads.json");
        let settings: Settings = serde_json::from_str(text).unwrap();
        assert_eq!(settings, Settings::default());
    }
}

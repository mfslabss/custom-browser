//! Notice when the tokens file changes on disk, so edits show up without a restart.
//!
//! A background thread checks the file's modification time and size a few times a second.
//! Polling is simple, needs no extra dependencies, and works the same on Linux, macOS and
//! Windows, including with editors that save by writing a new file and renaming it.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use super::tokens::Tokens;

const POLL_EVERY: Duration = Duration::from_millis(300);

/// What a reload produced: new tokens, or a message saying what is wrong with the file.
pub type Reload = Result<Tokens, String>;

/// Watch `path` and call `on_change` with the newly parsed file each time it changes.
/// The thread runs until the process exits.
pub fn spawn(path: PathBuf, on_change: impl Fn(Reload) + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("tokens-watch".into())
        .spawn(move || {
            let mut last = stamp(&path);
            loop {
                std::thread::sleep(POLL_EVERY);
                let now = stamp(&path);
                // A deleted file keeps the current look; it is picked up again once it returns.
                if now != last && now.is_some() {
                    on_change(super::load_file(&path));
                }
                last = now;
            }
        });
    if let Err(err) = spawned {
        eprintln!("theme: cannot watch the tokens file for changes: {err}");
    }
}

/// Modification time and size, or `None` if the file is missing.
fn stamp(path: &Path) -> Option<(SystemTime, u64)> {
    let meta = std::fs::metadata(path).ok()?;
    Some((meta.modified().ok()?, meta.len()))
}

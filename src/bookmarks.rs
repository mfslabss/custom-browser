//! Bookmarks: pages saved with the star in the address bar.
//!
//! Stored in `bookmarks.json` in the data folder (see [`crate::store`]), newest first:
//!
//! ```json
//! { "bookmarks": [ { "url": "https://servo.org/", "title": "Servo", "added": 1765580000 } ] }
//! ```
//!
//! `added` is seconds since 1970 (UTC). The file can be edited by hand while the browser is
//! closed.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::store;

pub const FILE_NAME: &str = "bookmarks.json";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Bookmark {
    pub url: String,
    #[serde(default)]
    pub title: String,
    /// When it was saved, in seconds since 1970 (UTC).
    #[serde(default)]
    pub added: u64,
}

/// The file's contents.
#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    bookmarks: Vec<Bookmark>,
}

pub struct Bookmarks {
    path: PathBuf,
    /// Newest first.
    list: Vec<Bookmark>,
    timer: store::SaveTimer,
}

impl Bookmarks {
    /// Read the bookmarks file. The second value is a problem to tell the user about.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let (file, error): (File, _) = store::load(path);
        let bookmarks = Self {
            path: path.to_owned(),
            list: file.bookmarks,
            timer: store::SaveTimer::default(),
        };
        (bookmarks, error)
    }

    pub fn list(&self) -> &[Bookmark] {
        &self.list
    }

    pub fn contains(&self, url: &str) -> bool {
        self.list.iter().any(|b| b.url == url)
    }

    /// Save `url` if it is not saved yet, otherwise remove it. Returns true if it is now
    /// saved.
    pub fn toggle(&mut self, url: &str, title: &str) -> bool {
        if self.contains(url) {
            self.remove(url);
            false
        } else {
            self.list.insert(
                0,
                Bookmark {
                    url: url.to_owned(),
                    title: title.to_owned(),
                    added: store::now(),
                },
            );
            self.timer.changed();
            true
        }
    }

    pub fn remove(&mut self, url: &str) {
        let before = self.list.len();
        self.list.retain(|b| b.url != url);
        if self.list.len() != before {
            self.timer.changed();
        }
    }

    /// When the file should next be written, if there are changes.
    pub fn save_due(&self) -> Option<std::time::Instant> {
        self.timer.due()
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.timer.done();
        let file = File {
            bookmarks: self.list.clone(),
        };
        store::write_json(&self.path, &file)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::temp_dir;

    #[test]
    fn toggle_adds_and_removes() {
        let dir = temp_dir("bookmarks-toggle");
        let (mut b, _) = Bookmarks::load(&dir.join(FILE_NAME));
        assert!(b.toggle("https://a.example/", "A"));
        assert!(b.toggle("https://b.example/", "B"));
        assert_eq!(b.list()[0].url, "https://b.example/", "newest first");
        assert!(b.save_due().is_some());
        assert!(!b.toggle("https://a.example/", "A"));
        assert!(!b.contains("https://a.example/"));
        assert_eq!(b.list().len(), 1);
    }

    #[test]
    fn saved_bookmarks_come_back() {
        let dir = temp_dir("bookmarks-save");
        let path = dir.join(FILE_NAME);
        let (mut b, _) = Bookmarks::load(&path);
        b.toggle("https://servo.org/", "Servo");
        b.save().unwrap();
        assert!(b.save_due().is_none());
        let (again, err) = Bookmarks::load(&path);
        assert_eq!(err, None);
        assert_eq!(again.list(), b.list());
    }
}

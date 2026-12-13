//! History: the pages that were visited, one entry per address, most recent first.
//!
//! Stored in `history.json` in the data folder (see [`crate::store`]), one entry per line:
//!
//! ```json
//! { "visits": [
//! {"url":"https://servo.org/","title":"Servo","last_visit":1765580000,"count":3}
//! ] }
//! ```
//!
//! Every entry keeps the address and the page title, so a later "search your own stuff"
//! feature can look through [`History::entries`] (or this file) without any change here.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::store;

pub const FILE_NAME: &str = "history.json";

/// The most entries kept. Older ones are dropped, so the file stays small (about 1 MB at
/// most) and quick to write.
pub const MAX_ENTRIES: usize = 5000;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Visit {
    pub url: String,
    #[serde(default)]
    pub title: String,
    /// The latest visit, in seconds since 1970 (UTC).
    #[serde(default)]
    pub last_visit: u64,
    /// How many times the page was loaded.
    #[serde(default)]
    pub count: u32,
}

/// The file's contents.
#[derive(Debug, Default, Serialize, Deserialize)]
struct File {
    #[serde(default)]
    visits: Vec<Visit>,
}

/// Pages worth keeping in history and bookmarks: web pages and local files. Blank pages and
/// `data:` pages (such as the built-in start page) are left out.
pub fn worth_keeping(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https" | "file")
}

pub struct History {
    path: PathBuf,
    /// Most recent first.
    entries: Vec<Visit>,
    timer: store::SaveTimer,
}

impl History {
    /// Read the history file. The second value is a problem to tell the user about.
    pub fn load(path: &Path) -> (Self, Option<String>) {
        let (file, error): (File, _) = store::load(path);
        let history = Self {
            path: path.to_owned(),
            entries: file.visits,
            timer: store::SaveTimer::default(),
        };
        (history, error)
    }

    /// Every entry, most recent first.
    pub fn entries(&self) -> &[Visit] {
        &self.entries
    }

    /// A page finished loading.
    pub fn record(&mut self, url: &Url, title: &str) {
        if !worth_keeping(url) {
            return;
        }
        let url = url.as_str();
        let mut visit = match self.entries.iter().position(|v| v.url == url) {
            Some(index) => self.entries.remove(index),
            None => Visit {
                url: url.to_owned(),
                title: String::new(),
                last_visit: 0,
                count: 0,
            },
        };
        if !title.trim().is_empty() {
            visit.title = title.to_owned();
        }
        visit.last_visit = store::now();
        visit.count = visit.count.saturating_add(1);
        self.entries.insert(0, visit);
        self.entries.truncate(MAX_ENTRIES);
        self.timer.changed();
    }

    /// A page changed its title after it loaded.
    pub fn set_title(&mut self, url: &Url, title: &str) {
        if title.trim().is_empty() {
            return;
        }
        if let Some(visit) = self.entries.iter_mut().find(|v| v.url == url.as_str())
            && visit.title != title
        {
            visit.title = title.to_owned();
            self.timer.changed();
        }
    }

    pub fn remove(&mut self, url: &str) {
        let before = self.entries.len();
        self.entries.retain(|v| v.url != url);
        if self.entries.len() != before {
            self.timer.changed();
        }
    }

    /// Forget every page.
    pub fn clear(&mut self) {
        self.entries.clear();
        self.timer.changed();
    }

    /// When the file should next be written, if there are changes.
    pub fn save_due(&self) -> Option<std::time::Instant> {
        self.timer.due()
    }

    pub fn save(&mut self) -> Result<(), String> {
        self.timer.done();
        store::write(&self.path, &self.file_text())
    }

    /// The file's text: one entry per line, so it stays readable and quick to write.
    fn file_text(&self) -> String {
        let lines: Vec<String> = self
            .entries
            .iter()
            .filter_map(|v| serde_json::to_string(v).ok())
            .collect();
        if lines.is_empty() {
            "{ \"visits\": [] }\n".to_owned()
        } else {
            format!("{{ \"visits\": [\n{}\n] }}\n", lines.join(",\n"))
        }
    }
}

/// How long ago `then` was, in words: "just now", "5 min ago", "3 days ago".
pub fn ago(then: u64, now: u64) -> String {
    let secs = now.saturating_sub(then);
    let (minute, hour, day) = (60, 60 * 60, 24 * 60 * 60);
    match secs {
        s if s < minute => "just now".to_owned(),
        s if s < hour => format!("{} min ago", s / minute),
        s if s < day => format!("{} h ago", s / hour),
        s if s < 2 * day => "yesterday".to_owned(),
        s if s < 60 * day => format!("{} days ago", s / day),
        s if s < 730 * day => format!("{} months ago", s / (30 * day)),
        s => format!("{} years ago", s / (365 * day)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::temp_dir;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn one_entry_per_address_most_recent_first() {
        let dir = temp_dir("history-record");
        let (mut h, _) = History::load(&dir.join(FILE_NAME));
        h.record(&url("https://a.example/"), "A");
        h.record(&url("https://b.example/"), "B");
        h.record(&url("https://a.example/"), "");
        let urls: Vec<_> = h.entries().iter().map(|v| v.url.as_str()).collect();
        assert_eq!(urls, ["https://a.example/", "https://b.example/"]);
        assert_eq!(h.entries()[0].count, 2);
        assert_eq!(
            h.entries()[0].title,
            "A",
            "an empty title keeps the old one"
        );
    }

    #[test]
    fn blank_and_data_pages_are_not_kept() {
        let dir = temp_dir("history-skip");
        let (mut h, _) = History::load(&dir.join(FILE_NAME));
        h.record(&url("about:blank"), "");
        h.record(&url("data:text/html,hi"), "Hi");
        assert!(h.entries().is_empty());
        assert!(h.save_due().is_none());
        h.record(&url("file:///tmp/page.html"), "Page");
        assert_eq!(h.entries().len(), 1);
    }

    #[test]
    fn titles_update_remove_and_clear() {
        let dir = temp_dir("history-edit");
        let (mut h, _) = History::load(&dir.join(FILE_NAME));
        h.record(&url("https://a.example/"), "");
        h.set_title(&url("https://a.example/"), "Later title");
        assert_eq!(h.entries()[0].title, "Later title");
        h.record(&url("https://b.example/"), "B");
        h.remove("https://a.example/");
        assert_eq!(h.entries().len(), 1);
        h.clear();
        assert!(h.entries().is_empty());
    }

    #[test]
    fn old_entries_are_dropped() {
        let dir = temp_dir("history-cap");
        let (mut h, _) = History::load(&dir.join(FILE_NAME));
        for i in 0..MAX_ENTRIES + 3 {
            h.record(&url(&format!("https://example.org/{i}")), "");
        }
        assert_eq!(h.entries().len(), MAX_ENTRIES);
        let newest = format!("https://example.org/{}", MAX_ENTRIES + 2);
        assert_eq!(h.entries()[0].url, newest);
    }

    #[test]
    fn saved_history_comes_back() {
        let dir = temp_dir("history-save");
        let path = dir.join(FILE_NAME);
        let (mut h, _) = History::load(&path);
        h.save().unwrap();
        assert!(History::load(&path).0.entries().is_empty());
        h.record(&url("https://a.example/"), "A \"quoted\"");
        h.record(&url("https://b.example/"), "B");
        h.save().unwrap();
        let (again, err) = History::load(&path);
        assert_eq!(err, None);
        assert_eq!(again.entries(), h.entries());
    }

    #[test]
    fn ago_in_words() {
        assert_eq!(ago(100, 130), "just now");
        assert_eq!(ago(0, 5 * 60), "5 min ago");
        assert_eq!(ago(0, 3 * 3600), "3 h ago");
        assert_eq!(ago(0, 30 * 3600), "yesterday");
        assert_eq!(ago(0, 10 * 86400), "10 days ago");
        assert_eq!(ago(200, 100), "just now");
    }
}

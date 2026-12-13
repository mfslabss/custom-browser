//! What gets exported: the page's title, address and text, as Markdown.

use serde::Deserialize;

/// The script that reads the page. It runs inside the page and returns one JSON string.
pub const CAPTURE_SCRIPT: &str = include_str!("capture.js");

/// Largest page text kept, so a giant page cannot fill memory or a note app.
pub const MAX_TEXT: usize = 400_000;

/// One captured page (or selection).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
pub struct Note {
    pub title: String,
    pub url: String,
    /// The text came from a selection rather than the whole page.
    pub selection: bool,
    /// The text, already Markdown.
    pub markdown: String,
    /// The day and time on your computer when it was captured (`2026-12-13`, `14:05`).
    pub date: String,
    pub time: String,
}

impl Note {
    /// Read what [`CAPTURE_SCRIPT`] returned.
    pub fn from_capture(json: &str) -> Result<Self, String> {
        let mut note: Self =
            serde_json::from_str(json).map_err(|e| format!("could not read the page: {e}"))?;
        if note.title.trim().is_empty() {
            note.title = note.url.clone();
        }
        if note.title.trim().is_empty() {
            note.title = "Untitled page".to_owned();
        }
        note.title = note.title.split_whitespace().collect::<Vec<_>>().join(" ");
        if note.markdown.len() > MAX_TEXT {
            let mut end = MAX_TEXT;
            while !note.markdown.is_char_boundary(end) {
                end -= 1;
            }
            note.markdown.truncate(end);
            note.markdown.push_str("\n\n…");
        }
        Ok(note)
    }

    /// The note as Markdown with a heading and the source link, for apps and the
    /// clipboard.
    pub fn body(&self) -> String {
        let mut text = format!("# {}\n\nSource: <{}>", self.title, self.url);
        if !self.date.is_empty() {
            text.push_str(&format!("  \nSaved: {} {}", self.date, self.time));
        }
        if !self.markdown.is_empty() {
            text.push_str("\n\n");
            text.push_str(&self.markdown);
        }
        text.push('\n');
        text
    }

    /// The note without its `# Title` line, for apps that keep the title separately.
    pub fn body_without_title(&self) -> String {
        let body = self.body();
        match body.split_once("\n\n") {
            Some((_, rest)) => rest.to_owned(),
            None => body,
        }
    }

    /// The note as a Markdown file: the same text with a small header of properties
    /// ("front matter") that Obsidian, Logseq and others show as the note's details.
    pub fn file_text(&self, screenshot: Option<&str>) -> String {
        let mut text = format!(
            "---\ntitle: {}\nsource: {}\nsaved: {} {}\n---\n\n",
            yaml_string(&self.title),
            yaml_string(&self.url),
            self.date,
            self.time
        );
        text.push_str(&self.body());
        if let Some(image) = screenshot {
            text.push_str(&format!("\n![Screenshot]({})\n", image.replace(' ', "%20")));
        }
        text
    }

    /// A safe file name for the note, without the `.md` ending: the date and title, with
    /// characters that Windows, macOS or Linux refuse in file names left out.
    pub fn file_stem(&self) -> String {
        let mut name = String::new();
        for c in self.title.chars() {
            if c.is_control() || r#"<>:"/\|?*#[]^"#.contains(c) {
                name.push(' ');
            } else {
                name.push(c);
            }
        }
        let mut name: String = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.chars().count() > 80 {
            name = name
                .chars()
                .take(80)
                .collect::<String>()
                .trim_end()
                .to_owned();
        }
        // Windows refuses a few names whatever their ending, and names that end in a dot.
        let upper = name.to_ascii_uppercase();
        let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&upper.as_str())
            || ((upper.starts_with("COM") || upper.starts_with("LPT")) && upper.len() == 4);
        let name = name.trim_end_matches('.').to_owned();
        let name = if name.is_empty() || reserved {
            "Page".to_owned()
        } else {
            name
        };
        if self.date.is_empty() {
            name
        } else {
            format!("{} {name}", self.date)
        }
    }
}

/// A value in double quotes, so a title with `:` or `#` cannot break the header.
fn yaml_string(text: &str) -> String {
    let escaped: String = text
        .chars()
        .filter(|c| !c.is_control())
        .collect::<String>()
        .replace('\\', "\\\\")
        .replace('"', "\\\"");
    format!("\"{escaped}\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note() -> Note {
        Note::from_capture(
            r#"{"title":"A: \"quoted\" / page?","url":"https://example.com/a","selection":false,
                "markdown":"Hello **world**","date":"2026-12-13","time":"14:05"}"#,
        )
        .unwrap()
    }

    #[test]
    fn markdown_has_title_link_and_text() {
        let body = note().body();
        assert!(body.starts_with("# A: \"quoted\" / page?\n\nSource: <https://example.com/a>"));
        assert!(body.contains("Saved: 2026-12-13 14:05"));
        assert!(body.ends_with("Hello **world**\n"));
    }

    #[test]
    fn file_header_is_quoted() {
        let text = note().file_text(Some("shot one.png"));
        assert!(text.starts_with("---\ntitle: \"A: \\\"quoted\\\" / page?\"\n"));
        assert!(text.ends_with("![Screenshot](shot%20one.png)\n"));
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(note().file_stem(), "2026-12-13 A quoted page");
        let mut n = note();
        n.title = "CON".to_owned();
        n.date.clear();
        assert_eq!(n.file_stem(), "Page");
        n.title = "...".to_owned();
        assert_eq!(n.file_stem(), "Page");
        n.title = "x".repeat(200);
        assert_eq!(n.file_stem().len(), 80);
    }

    #[test]
    fn empty_title_falls_back_to_address() {
        let n = Note::from_capture(r#"{"url":"https://example.com/"}"#).unwrap();
        assert_eq!(n.title, "https://example.com/");
    }
}

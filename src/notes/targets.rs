//! The list of note apps you can export to. It comes from a `notes` plugin pack (data
//! only), and each entry names one of the ways of sending a note that the browser itself
//! knows (see [`Method`]). A pack can never add a new way, only use the ones here.

use serde::{Deserialize, Serialize};

use super::note::Note;

/// How a note reaches the app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Method {
    /// Save a Markdown file into a folder you pick (an Obsidian vault, a Logseq graph's
    /// `pages` folder, or any folder Joplin, Typora and others can import from).
    Folder,
    /// Put the Markdown on the clipboard, to paste into the app.
    Clipboard,
    /// Open the app's own link (for example `obsidian://new?...`) with the note in it.
    Url,
    /// Start an email to the app's "email in" address in your mail program.
    Email,
    /// Joplin's Web Clipper service on your own computer.
    Joplin,
    /// The Notion API, with an integration token.
    Notion,
    /// Anytype's local API on your own computer.
    Anytype,
    /// The Capacities API (beta), with an API token.
    Capacities,
    /// Apple Notes, through macOS's built-in `osascript`. macOS only.
    AppleNotes,
}

impl Method {
    /// Whether this way needs a secret token, kept in the system's password store.
    pub fn needs_token(self) -> bool {
        matches!(
            self,
            Self::Joplin | Self::Notion | Self::Anytype | Self::Capacities
        )
    }

    /// Whether this way works on the computer the browser runs on.
    pub fn available(self) -> bool {
        !matches!(self, Self::AppleNotes) || cfg!(target_os = "macos")
    }
}

/// App links the browser is willing to open. Opening a link hands it to the operating
/// system, so only note apps' own links are allowed, never `file:`, scripts or other
/// programs' links. A new app link needs a change here, reviewed like any code.
pub const ALLOWED_SCHEMES: &[&str] = &["obsidian", "bear", "upnote", "craftdocs", "logseq"];

/// One app in the list.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Target {
    /// Short name, lowercase letters, digits and `-`; used to remember your settings.
    pub id: String,
    pub name: String,
    pub method: Method,
    /// For [`Method::Url`]: the link, with `{title}`, `{markdown}` (the whole note),
    /// `{body}` (the note without its title line), `{url}` and any of
    /// your own settings (such as `{vault}`) in braces. Each is filled in and encoded.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    /// For [`Method::Email`]: a fixed address, such as OneNote's `me@onenote.com`. Left
    /// empty, you type your own (Evernote gives each account its own address).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub to: String,
    /// The app only exists on Apple devices, so it is hidden on Windows and Linux.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub apple_only: bool,
    /// A line of help shown under the app's name.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub help: String,
}

/// The `notes` part of a pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NotesPack {
    pub targets: Vec<Target>,
}

impl NotesPack {
    /// Read and check the `notes` part of a pack.
    pub fn from_value(value: &serde_json::Value) -> Result<Self, String> {
        let pack: Self = serde_json::from_value(value.clone()).map_err(|e| e.to_string())?;
        if pack.targets.is_empty() {
            return Err("a notes pack needs at least one target".to_owned());
        }
        if pack.targets.len() > 100 {
            return Err("a notes pack can list at most 100 targets".to_owned());
        }
        for (i, target) in pack.targets.iter().enumerate() {
            target.validate()?;
            if pack.targets[..i].iter().any(|t| t.id == target.id) {
                return Err(format!("target \"{}\" is listed twice", target.id));
            }
        }
        Ok(pack)
    }
}

impl Target {
    fn validate(&self) -> Result<(), String> {
        if !crate::plugins::valid_id(&self.id) {
            return Err(format!("\"{}\" is not a valid target id", self.id));
        }
        if self.name.trim().is_empty() {
            return Err(format!("target \"{}\" needs a name", self.id));
        }
        match self.method {
            Method::Url => {
                let scheme = self.url.split(':').next().unwrap_or_default();
                if !ALLOWED_SCHEMES.contains(&scheme) {
                    return Err(format!(
                        "target \"{}\": links starting with \"{scheme}:\" are not allowed",
                        self.id
                    ));
                }
                for field in self.fields() {
                    if !valid_field(&field) {
                        return Err(format!("target \"{}\": bad setting {{{field}}}", self.id));
                    }
                }
            }
            _ if !self.url.is_empty() => {
                return Err(format!(
                    "target \"{}\": only url targets have a url",
                    self.id
                ));
            }
            _ => {}
        }
        if !self.to.is_empty() && (self.method != Method::Email || !valid_email(&self.to)) {
            return Err(format!("target \"{}\": bad email address", self.id));
        }
        Ok(())
    }

    /// Whether this target works on the computer the browser runs on.
    pub fn available(&self) -> bool {
        self.method.available() && (!self.apple_only || cfg!(target_os = "macos"))
    }

    /// The settings you fill in for this target, besides a token: their names and labels.
    pub fn fields(&self) -> Vec<String> {
        match self.method {
            Method::Folder => vec!["folder".to_owned()],
            Method::Email if self.to.is_empty() => vec!["email".to_owned()],
            Method::Notion => vec!["page".to_owned()],
            Method::Anytype | Method::Capacities => vec!["space".to_owned()],
            Method::Url => {
                let mut fields = Vec::new();
                let mut rest = self.url.as_str();
                while let Some(start) = rest.find('{') {
                    let Some(len) = rest[start..].find('}') else {
                        break;
                    };
                    let name = &rest[start + 1..start + len];
                    if !["title", "markdown", "body", "url"].contains(&name)
                        && !fields.iter().any(|f| f == name)
                    {
                        fields.push(name.to_owned());
                    }
                    rest = &rest[start + len + 1..];
                }
                fields
            }
            _ => Vec::new(),
        }
    }

    /// Build the link for a [`Method::Url`] target. `get` gives your setting for a name.
    /// Text longer than `max_text` is cut, because very long links fail on some systems.
    pub fn fill_url(
        &self,
        note: &Note,
        get: impl Fn(&str) -> String,
        max_text: usize,
    ) -> (String, bool) {
        let (markdown, cut) = shorten(&note.body(), max_text);
        let (body, _) = shorten(&note.body_without_title(), max_text);
        let mut out = String::new();
        let mut rest = self.url.as_str();
        while let Some(start) = rest.find('{') {
            out.push_str(&rest[..start]);
            let Some(len) = rest[start..].find('}') else {
                out.push_str(&rest[start..]);
                rest = "";
                break;
            };
            let name = &rest[start + 1..start + len];
            let value = match name {
                "title" => note.title.clone(),
                "markdown" => markdown.clone(),
                "body" => body.clone(),
                "url" => note.url.clone(),
                other => get(other),
            };
            out.push_str(&encode(&value));
            rest = &rest[start + len + 1..];
        }
        out.push_str(rest);
        (out, cut)
    }
}

/// Labels for the settings, as shown in the Notes panel.
pub fn field_label(name: &str) -> &str {
    match name {
        "folder" => "Folder",
        "email" => "Your app's email address",
        "page" => "Parent page link or ID",
        "space" => "Space ID",
        "vault" => "Vault name",
        "spaceId" => "Space ID (from Copy Deeplink)",
        "notebook" => "Notebook",
        other => other,
    }
}

fn valid_field(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 32
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

pub fn valid_email(address: &str) -> bool {
    let mut parts = address.split('@');
    matches!(
        (parts.next(), parts.next(), parts.next()),
        (Some(user), Some(host), None)
            if !user.is_empty() && host.contains('.')
                && address.chars().all(|c| c.is_ascii_graphic() && !"<>?&=,;\"'".contains(c))
    )
}

/// Cut text to at most `max` bytes on a character boundary. Returns whether it was cut.
pub fn shorten(text: &str, max: usize) -> (String, bool) {
    if text.len() <= max {
        return (text.to_owned(), false);
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    (format!("{}\n\n…", &text[..end]), true)
}

/// Percent-encode everything but letters, digits and `-._~`, so a value can go anywhere
/// in a link (spaces become `%20`, which every app reads, unlike `+`).
pub fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn target(json: &str) -> Result<NotesPack, String> {
        NotesPack::from_value(&serde_json::from_str(json).unwrap())
    }

    #[test]
    fn url_targets_fill_and_encode() {
        let pack = target(
            r#"{"targets":[{"id":"obsidian","name":"Obsidian","method":"url",
                "url":"obsidian://new?vault={vault}&file={title}&content={markdown}"}]}"#,
        )
        .unwrap();
        let t = &pack.targets[0];
        assert_eq!(t.fields(), ["vault"]);
        let note = Note {
            title: "A & B".into(),
            url: "https://x.y/".into(),
            markdown: "hi".into(),
            ..Note::default()
        };
        let (url, cut) = t.fill_url(&note, |_| "My Vault".into(), 10_000);
        assert!(!cut);
        assert!(
            url.starts_with("obsidian://new?vault=My%20Vault&file=A%20%26%20B&content=%23%20A")
        );
        let (_, cut) = t.fill_url(&note, |_| String::new(), 5);
        assert!(cut);
    }

    #[test]
    fn unsafe_targets_are_refused() {
        for bad in [
            r#"{"targets":[{"id":"x","name":"X","method":"url","url":"file:///etc/passwd"}]}"#,
            r#"{"targets":[{"id":"x","name":"X","method":"url","url":"ms-settings:{a}"}]}"#,
            r#"{"targets":[{"id":"x","name":"X","method":"url","url":"obsidian://{a b}"}]}"#,
            r#"{"targets":[{"id":"x","name":"X","method":"folder","url":"obsidian://"}]}"#,
            r#"{"targets":[{"id":"x","name":"X","method":"email","to":"a@b.c?cc=evil"}]}"#,
            r#"{"targets":[{"id":"X","name":"X","method":"clipboard"}]}"#,
            r#"{"targets":[{"id":"x","name":"X","method":"run-program"}]}"#,
            r#"{"targets":[]}"#,
        ] {
            assert!(target(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn email_check() {
        assert!(valid_email("me@onenote.com"));
        assert!(!valid_email("me@onenote"));
        assert!(!valid_email("a@b@c.d"));
    }
}

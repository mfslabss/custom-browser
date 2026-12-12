//! The browser's own search layer.
//!
//! Anything typed that is not an address (in the address bar, or in the start page's
//! search box) goes through one [`SearchProvider`]. Which provider is used is a setting in
//! `settings/search.json`, so it can be swapped without touching code.
//!
//! The only provider today is [`UrlTemplate`]: it puts the words into a search engine's
//! address, such as `https://duckduckgo.com/html/?q={query}`. The trait is the seam for
//! later ones, for example a small index of our own that answers with a local results
//! page, as an emergency exit if outside search engines stop being usable.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use url::Url;

/// Turns search words into the page that shows the results.
pub trait SearchProvider {
    /// Name for messages, such as "DuckDuckGo".
    fn name(&self) -> &str;
    /// The page to load for `query`, or `None` if there is nothing to search for.
    fn results_url(&self, query: &str) -> Option<Url>;
}

/// The placeholder in a [`UrlTemplate`] that the search words replace.
pub const QUERY: &str = "{query}";

/// A search engine reached by putting the words into its address.
#[derive(Debug, Clone, PartialEq)]
pub struct UrlTemplate {
    name: String,
    template: String,
}

impl UrlTemplate {
    /// Check the template: it must contain `{query}` and be a web address once filled in.
    pub fn new(name: &str, template: &str) -> Result<Self, String> {
        if !template.contains(QUERY) {
            return Err(format!(
                "the search url must contain {QUERY}: \"{template}\""
            ));
        }
        let url = Url::parse(&template.replace(QUERY, "test"))
            .map_err(|e| format!("the search url \"{template}\" is not a valid address: {e}"))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(format!(
                "the search url must start with https:// or http://: \"{template}\""
            ));
        }
        Ok(Self {
            name: name.to_owned(),
            template: template.to_owned(),
        })
    }
}

impl SearchProvider for UrlTemplate {
    fn name(&self) -> &str {
        &self.name
    }

    fn results_url(&self, query: &str) -> Option<Url> {
        let query = query.trim();
        if query.is_empty() {
            return None;
        }
        let words: String = url::form_urlencoded::byte_serialize(query.as_bytes()).collect();
        Url::parse(&self.template.replace(QUERY, &words)).ok()
    }
}

/// `settings/search.json`. Only one kind of provider exists so far; a `"kind"` field can
/// choose between them once there is a second.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// Shown in messages.
    pub name: String,
    /// The search engine's address with `{query}` where the search words go.
    pub url: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            name: "DuckDuckGo".to_owned(),
            url: "https://duckduckgo.com/html/?q={query}".to_owned(),
        }
    }
}

impl Settings {
    pub fn provider(&self) -> Result<Box<dyn SearchProvider>, String> {
        Ok(Box::new(UrlTemplate::new(&self.name, &self.url)?))
    }
}

/// Environment variable that points at a different search settings file.
pub const PATH_ENV: &str = "CUSTOM_BROWSER_SEARCH";
/// Where the settings are looked for when [`PATH_ENV`] is not set.
pub const DEFAULT_PATH: &str = "settings/search.json";

pub fn settings_path() -> PathBuf {
    std::env::var_os(PATH_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_PATH))
}

/// The provider to use: from the settings file if it is there and valid, otherwise the
/// built-in default. The second value is a problem to tell the user about, if any.
pub fn load(path: &Path) -> (Box<dyn SearchProvider>, Option<String>) {
    let fallback = || {
        Settings::default()
            .provider()
            .expect("built-in search settings are valid")
    };
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(_) => return (fallback(), None),
    };
    let parsed = serde_json::from_str::<Settings>(&text)
        .map_err(|e| e.to_string())
        .and_then(|s| s.provider());
    match parsed {
        Ok(provider) => (provider, None),
        Err(err) => (
            fallback(),
            Some(format!(
                "{}: {err}, so searches use the built-in default",
                path.display()
            )),
        ),
    }
}

/// The search words, if `url` is the start page's search box submitting. That box sends
/// its words to `http://search.invalid/?q=...`, which is never loaded: the browser catches
/// it (see `browser.rs`) and hands the words to the search layer instead. `.invalid` is
/// reserved and can never be a real website.
pub fn internal_query(url: &Url) -> Option<String> {
    if url.host_str() != Some("search.invalid") {
        return None;
    }
    url.query_pairs()
        .find(|(key, _)| key == "q")
        .map(|(_, value)| value.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_FILE: &str = include_str!("../settings/search.json");

    #[test]
    fn default_file_matches_built_in_settings() {
        let file: Settings = serde_json::from_str(DEFAULT_FILE).unwrap();
        assert_eq!(file, Settings::default());
    }

    #[test]
    fn template_fills_in_words() {
        let p = UrlTemplate::new("Test", "https://example.org/find?q={query}&lang=en").unwrap();
        assert_eq!(
            p.results_url(" rust & servo ").unwrap().as_str(),
            "https://example.org/find?q=rust+%26+servo&lang=en"
        );
        assert_eq!(p.results_url("  "), None);
    }

    #[test]
    fn bad_templates_are_refused() {
        assert!(UrlTemplate::new("x", "https://example.org/").is_err());
        assert!(UrlTemplate::new("x", "not a url {query}").is_err());
        assert!(UrlTemplate::new("x", "file:///{query}").is_err());
    }

    #[test]
    fn start_page_box_is_recognised() {
        let url = Url::parse("http://search.invalid/?q=hello+world").unwrap();
        assert_eq!(internal_query(&url).as_deref(), Some("hello world"));
        let other = Url::parse("https://example.org/?q=hello").unwrap();
        assert_eq!(internal_query(&other), None);
    }
}

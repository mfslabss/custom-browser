//! What to load when someone types into the address bar and presses Enter.

use url::Url;

/// Search engine used when the text is not an address. `{}` is replaced by the search
/// words. DuckDuckGo's plain HTML page works well in Servo.
pub const SEARCH_URL: &str = "https://duckduckgo.com/html/?q={}";

/// Schemes that are taken as a full address when typed with their `:`.
const SCHEMES: &[&str] = &["http", "https", "file", "data", "about", "view-source"];

/// Turn address bar text into a URL: a full address, a bare domain such as `example.com`
/// or `localhost:8000`, a path to a local file, or otherwise a web search.
/// Returns `None` for blank text.
pub fn parse(input: &str) -> Option<Url> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(url) = Url::parse(text)
        && SCHEMES.contains(&url.scheme())
    {
        return Some(url);
    }
    if looks_like_host(text) {
        let scheme = if is_local(text) { "http" } else { "https" };
        if let Ok(url) = Url::parse(&format!("{scheme}://{text}")) {
            return Some(url);
        }
    }
    if let Some(url) = local_file(text) {
        return Some(url);
    }
    search(text)
}

/// The text to show in the address bar for a page's URL. A blank page shows nothing, so
/// you can start typing straight away.
pub fn display(url: Option<&Url>) -> String {
    match url {
        Some(url) if url.as_str() != "about:blank" => url.to_string(),
        _ => String::new(),
    }
}

fn search(text: &str) -> Option<Url> {
    let words: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
    Url::parse(&SEARCH_URL.replace("{}", &words)).ok()
}

/// `example.com`, `example.com/path`, `localhost`, `localhost:3000`, `192.168.1.1:80`: no
/// spaces, and a host part with a dot or that is `localhost`.
fn looks_like_host(text: &str) -> bool {
    if text.chars().any(char::is_whitespace) {
        return false;
    }
    let host_and_port = text.split(['/', '?', '#']).next().unwrap_or_default();
    let host = match host_and_port.rsplit_once(':') {
        Some((host, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => host,
        Some(_) => return false,
        None => host_and_port,
    };
    if host.eq_ignore_ascii_case("localhost") {
        return true;
    }
    // A dot that is not at either end, and only characters a host name can have.
    host.contains('.')
        && !host.starts_with('.')
        && !host.ends_with('.')
        && host
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '.')
}

fn is_local(text: &str) -> bool {
    let host = text.split([':', '/']).next().unwrap_or_default();
    host.eq_ignore_ascii_case("localhost")
        || host.starts_with("127.")
        || host.starts_with("192.168.")
}

/// A path to a file that exists, such as `C:\pages\index.html` or `./page.html`.
fn local_file(text: &str) -> Option<Url> {
    let path = std::path::Path::new(text);
    if !path.exists() {
        return None;
    }
    let path = std::path::absolute(path).ok()?;
    Url::from_file_path(path).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> String {
        parse(text).map(String::from).unwrap_or_default()
    }

    #[test]
    fn full_addresses_are_kept() {
        assert_eq!(p("https://servo.org/"), "https://servo.org/");
        assert_eq!(
            p("  http://example.com/a?b=c  "),
            "http://example.com/a?b=c"
        );
        assert_eq!(p("about:blank"), "about:blank");
        assert_eq!(p("data:text/html,hi"), "data:text/html,hi");
    }

    #[test]
    fn bare_domains_get_a_scheme() {
        assert_eq!(p("servo.org"), "https://servo.org/");
        assert_eq!(
            p("en.wikipedia.org/wiki/Rust"),
            "https://en.wikipedia.org/wiki/Rust"
        );
        assert_eq!(p("localhost:8000"), "http://localhost:8000/");
        assert_eq!(p("localhost"), "http://localhost/");
        assert_eq!(p("127.0.0.1:3000/x"), "http://127.0.0.1:3000/x");
    }

    #[test]
    fn other_text_is_searched() {
        assert_eq!(p("rust lang"), "https://duckduckgo.com/html/?q=rust+lang");
        assert_eq!(p("servo"), "https://duckduckgo.com/html/?q=servo");
        assert_eq!(
            p("what is 1+1?"),
            "https://duckduckgo.com/html/?q=what+is+1%2B1%3F"
        );
        assert_eq!(
            p("v1.2 release notes"),
            "https://duckduckgo.com/html/?q=v1.2+release+notes"
        );
        assert_eq!(p("foo:bar"), "https://duckduckgo.com/html/?q=foo%3Abar");
    }

    #[test]
    fn blank_text_loads_nothing() {
        assert_eq!(parse("   "), None);
    }

    #[test]
    fn blank_page_shows_empty_address() {
        let blank = Url::parse("about:blank").unwrap();
        assert_eq!(display(Some(&blank)), "");
        let page = Url::parse("https://servo.org/").unwrap();
        assert_eq!(display(Some(&page)), "https://servo.org/");
        assert_eq!(display(None), "");
    }
}

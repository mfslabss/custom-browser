//! Filling a page's login form, and reading one to save it. Only ever on a click in the
//! Passwords panel, never by itself.
//!
//! Servo 0.9 has no form events for embedders, but it can run a script in the page when
//! the browser asks (`WebView::evaluate_javascript`). The scripts here run in the top-level
//! page only (never in frames inside it), and check the page's origin again themselves, so
//! a page that navigated away in the meantime gets nothing.

use std::collections::HashMap;

use servo::JSValue;
use url::Url;
use zeroize::{Zeroize, Zeroizing};

/// The origin a login belongs to, such as `https://example.com` or
/// `http://localhost:8080`. Only http and https pages have one.
pub fn origin_of(url: &Url) -> Option<String> {
    match url.scheme() {
        "http" | "https" => Some(url.origin().ascii_serialization()),
        _ => None,
    }
}

/// Turn what was typed in the Site box (or a URL from an imported file) into the stored
/// site: the origin when it is a web address (`example.com/login` becomes
/// `https://example.com`), otherwise the text as typed.
pub fn site_from_input(text: &str) -> String {
    let text = text.trim();
    let with_scheme = if text.contains("://") {
        text.to_owned()
    } else {
        format!("https://{text}")
    };
    match Url::parse(&with_scheme) {
        Ok(url)
            if url
                .host_str()
                .is_some_and(|h| h.contains('.') || h == "localhost") =>
        {
            origin_of(&url).unwrap_or_else(|| text.to_owned())
        }
        _ => text.to_owned(),
    }
}

/// A JavaScript string literal for `text` (JSON strings are valid JavaScript).
fn literal(text: &str) -> Zeroizing<String> {
    Zeroizing::new(serde_json::to_string(text).unwrap_or_else(|_| "\"\"".to_owned()))
}

/// Shared part of both scripts: find the visible password field and the username field
/// just before it.
const FIND_FIELDS: &str = r#"
  var visible = function (el) {
    return !el.disabled && (el.offsetWidth > 0 || el.offsetHeight > 0);
  };
  var passwords = Array.prototype.slice.call(
    document.querySelectorAll('input[type="password"]')).filter(visible);
  var password = passwords.filter(function (p) { return p.value; })[0] || passwords[0] || null;
  var user = null;
  if (password) {
    var scope = password.form || document;
    var inputs = scope.querySelectorAll('input');
    for (var i = 0; i < inputs.length; i++) {
      var el = inputs[i];
      if (el === password) break;
      var type = (el.getAttribute('type') || 'text').toLowerCase();
      if ((type === 'text' || type === 'email' || type === 'tel') && visible(el)) user = el;
    }
  }
"#;

/// The script that fills `username` and `password` into the page, if its origin is still
/// `origin`. It returns "filled", "no-form" or "wrong-origin".
pub fn fill_script(origin: &str, username: &str, password: &str) -> Zeroizing<String> {
    let mut script = Zeroizing::new(String::new());
    script.push_str("(function (origin, name, secret) {\n");
    script.push_str(
        "  if (window.top !== window || location.origin !== origin) return 'wrong-origin';\n",
    );
    script.push_str(FIND_FIELDS);
    script.push_str(
        r#"
  if (!password) return 'no-form';
  var set = function (el, value) {
    el.focus();
    el.value = value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
  };
  if (user && name) set(user, name);
  set(password, secret);
  return 'filled';
})("#,
    );
    script.push_str(&literal(origin));
    script.push_str(", ");
    script.push_str(&literal(username));
    script.push_str(", ");
    script.push_str(&literal(password));
    script.push_str(");");
    script
}

/// The script that reads the login typed into the page, to save it. It returns an object
/// `{ origin, username, password }`, or a string saying why it could not.
pub fn read_script() -> String {
    format!(
        "(function () {{\n  if (window.top !== window) return 'wrong-origin';\n{FIND_FIELDS}\n  \
         if (!password || !password.value) return 'no-form';\n  \
         return {{ origin: location.origin, username: user ? user.value : '', password: password.value }};\n}})();"
    )
}

/// A login read from a page.
pub struct ReadLogin {
    pub origin: String,
    pub username: String,
    pub password: Zeroizing<String>,
}

/// What a fill or read script answered, in words for the panel.
pub fn explain(answer: &str) -> &'static str {
    match answer {
        "filled" => "Filled in. Check the page, then log in.",
        "no-form" => "No password box was found on this page.",
        "wrong-origin" => "The page changed, so nothing was filled in.",
        _ => "The page did not answer.",
    }
}

/// Take the result of [`read_script`]. Wipes the password from `value`.
pub fn take_read(value: JSValue) -> Result<ReadLogin, &'static str> {
    let JSValue::Object(mut map) = value else {
        return Err(match value {
            JSValue::String(s) => explain(&s),
            _ => explain(""),
        });
    };
    let take = |key: &str, map: &mut HashMap<String, JSValue>| match map.remove(key) {
        Some(JSValue::String(s)) => s,
        _ => String::new(),
    };
    let login = ReadLogin {
        origin: take("origin", &mut map),
        username: take("username", &mut map),
        password: Zeroizing::new(take("password", &mut map)),
    };
    for value in map.values_mut() {
        if let JSValue::String(s) = value {
            s.zeroize();
        }
    }
    if login.password.is_empty() {
        return Err(explain("no-form"));
    }
    Ok(login)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        let origin = |s: &str| origin_of(&Url::parse(s).unwrap());
        assert_eq!(
            origin("https://example.com/login?x=1").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(
            origin("http://localhost:8080/").as_deref(),
            Some("http://localhost:8080")
        );
        assert_eq!(
            origin("https://Example.COM:443/").as_deref(),
            Some("https://example.com")
        );
        assert_eq!(origin("file:///tmp/a.html"), None);
        assert_eq!(origin("data:text/html,hi"), None);
        // Look-alike hosts are different origins.
        assert_ne!(
            origin("https://example.com.evil.test/"),
            origin("https://example.com/")
        );
        assert_ne!(
            origin("http://example.com/"),
            origin("https://example.com/")
        );
    }

    #[test]
    fn typed_sites() {
        assert_eq!(site_from_input("example.com/login"), "https://example.com");
        assert_eq!(
            site_from_input(" https://a.b.example:8443/x "),
            "https://a.b.example:8443"
        );
        assert_eq!(
            site_from_input("http://localhost:3000"),
            "http://localhost:3000"
        );
        assert_eq!(site_from_input("My router"), "My router");
        assert_eq!(
            site_from_input("android://abc@com.example/"),
            "android://abc@com.example/"
        );
    }

    #[test]
    fn scripts_quote_values_safely() {
        let script = fill_script("https://example.com", "me", "a\"b'c</script>\\\n");
        assert!(script.contains(r#""a\"b'c</script>\\\n""#));
        assert!(script.contains("location.origin !== origin"));
        assert!(read_script().contains("password.value"));
    }

    #[test]
    fn reading_answers() {
        let mut map = HashMap::new();
        map.insert(
            "origin".to_owned(),
            JSValue::String("https://example.com".into()),
        );
        map.insert("username".to_owned(), JSValue::String("me".into()));
        map.insert("password".to_owned(), JSValue::String("pw".into()));
        let login = take_read(JSValue::Object(map)).unwrap();
        assert_eq!(login.origin, "https://example.com");
        assert_eq!(*login.password, "pw");
        assert!(take_read(JSValue::String("no-form".into())).is_err());
        assert!(take_read(JSValue::Null).is_err());
    }
}

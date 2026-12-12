//! Theming for the browser chrome, driven by design tokens.
//!
//! - [`tokens`]: the token names and their built-in values, and JSON parsing with checks.
//! - [`egui_style`]: how tokens become egui's style.
//! - [`watch`]: reloads the tokens file when it changes on disk.
//!
//! The tokens file is `theme/tokens.json` (relative to the folder the browser is started
//! from), or the path in the `CUSTOM_BROWSER_TOKENS` environment variable.

pub mod egui_style;
pub mod tokens;
pub mod watch;

use std::path::{Path, PathBuf};

pub use tokens::Tokens;

/// Environment variable that points at a different tokens file.
pub const PATH_ENV: &str = "CUSTOM_BROWSER_TOKENS";
/// Where the tokens file is looked for when [`PATH_ENV`] is not set.
pub const DEFAULT_PATH: &str = "theme/tokens.json";

/// The tokens file to use.
pub fn tokens_path() -> PathBuf {
    std::env::var_os(PATH_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_PATH))
}

/// Read and parse a tokens file. The error names the file and says what is wrong.
pub fn load_file(path: &Path) -> Result<Tokens, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Tokens::from_json(&text).map_err(|e| format!("{}: {e}", path.display()))
}

/// Tokens to start with: the file if it is there and valid, otherwise the built-in values.
/// The second value is a problem to show the user, if there was one.
pub fn load_startup(path: &Path) -> (Tokens, Option<String>) {
    if !path.exists() {
        println!(
            "theme: {} not found, using built-in tokens (create it to customise)",
            path.display()
        );
        return (Tokens::default(), None);
    }
    match load_file(path) {
        Ok(tokens) => {
            println!("theme: loaded {}", path.display());
            (tokens, None)
        }
        Err(err) => {
            eprintln!("theme: {err}");
            (Tokens::default(), Some(err))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_FILE: &str = include_str!("../../theme/tokens.json");

    /// `theme/tokens.json` must list every token with its built-in value. To rewrite it from
    /// the code, run `UPDATE_TOKENS=1 cargo test`.
    #[test]
    fn default_file_matches_built_in_tokens() {
        let expected = serde_json::to_string_pretty(&Tokens::default()).unwrap() + "\n";
        if std::env::var_os("UPDATE_TOKENS").is_some() {
            let path = concat!(env!("CARGO_MANIFEST_DIR"), "/theme/tokens.json");
            std::fs::write(path, &expected).unwrap();
            return;
        }
        assert_eq!(
            DEFAULT_FILE.replace("\r\n", "\n"),
            expected,
            "theme/tokens.json is out of date; run `UPDATE_TOKENS=1 cargo test` to rewrite it"
        );
        assert_eq!(Tokens::from_json(DEFAULT_FILE).unwrap(), Tokens::default());
    }

    #[test]
    fn partial_file_keeps_other_defaults() {
        let tokens = Tokens::from_json(r##"{ "color": { "accent": "#ff000080" } }"##).unwrap();
        assert_eq!(tokens.color.accent, tokens::Color::rgba(255, 0, 0, 128));
        assert_eq!(tokens.size, Tokens::default().size);
    }

    #[test]
    fn errors_are_readable() {
        let err = |json: &str| Tokens::from_json(json).unwrap_err();
        assert!(
            err(r#"{ "size": { "toolbar_heigth": 40 } }"#)
                .contains("unknown field `toolbar_heigth`")
        );
        assert!(err(r#"{ "color": { "text": "red" } }"#).contains("\"red\" is not a colour"));
        assert!(err(r#"{ "font": { "body": 1 } }"#).contains("font.body is 1"));
        assert!(err(r#"{ "size": { "toolbar_height": 30, } }"#).contains("line 1"));
    }

    #[test]
    fn colours_round_trip() {
        for text in ["#000000", "#1e90ff", "#7c9cff55"] {
            assert_eq!(tokens::Color::parse(text).unwrap().to_string(), text);
        }
        assert!(tokens::Color::parse("#12345").is_err());
        assert!(tokens::Color::parse("1e90ff").is_err());
    }

    #[test]
    fn style_builds_from_defaults() {
        let style = egui_style::to_style(&Tokens::default());
        assert_eq!(style.spacing.item_spacing, egui::vec2(8.0, 4.0));
        assert_eq!(
            style.visuals.panel_fill,
            egui::Color32::from_rgb(0x1b, 0x1b, 0x21)
        );
    }
}

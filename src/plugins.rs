//! Plugins, stage 1: data-only "packs" (see `docs/plugins.md`).
//!
//! A pack is one JSON file (`<id>.plugin.json`) that supplies data for something the
//! browser already reads: a `theme` pack holds design tokens, a `search` pack holds a search
//! engine address. Packs never run code. They are installed into the `plugins/` folder by
//! the `plugin` command, and "using" one copies its data into `theme/tokens.json` or
//! `settings/search.json`, so the running browser needs no plugin code at all yet.
//!
//! ```text
//! cargo run -- plugin list
//! cargo run -- plugin install <file or https:// address>
//! cargo run -- plugin use <id>
//! cargo run -- plugin remove <id>
//! ```

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::theme::Tokens;

/// Environment variable that points at a different plugins folder.
pub const DIR_ENV: &str = "CUSTOM_BROWSER_PLUGINS";
/// Where installed packs are kept when [`DIR_ENV`] is not set.
pub const DEFAULT_DIR: &str = "plugins";
/// File name ending of an installed pack.
pub const EXTENSION: &str = ".plugin.json";
/// Largest pack accepted, so a bad download cannot fill the disk or memory.
pub const MAX_BYTES: usize = 1024 * 1024;

/// Same setting as the search layer's (`src/search.rs`): where the search engine is read from.
const SEARCH_PATH_ENV: &str = "CUSTOM_BROWSER_SEARCH";
const SEARCH_DEFAULT_PATH: &str = "settings/search.json";

/// The folder installed packs live in.
pub fn plugins_dir() -> PathBuf {
    std::env::var_os(DIR_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_DIR))
}

fn search_path() -> PathBuf {
    std::env::var_os(SEARCH_PATH_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(SEARCH_DEFAULT_PATH))
}

/// Which part of the browser a pack feeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Theme,
    Search,
}

/// A search engine, in the same shape as `settings/search.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SearchPack {
    pub name: String,
    /// The engine's address with `{query}` where the search words go.
    pub url: String,
}

/// The contents of a `.plugin.json` file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Pack {
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    pub kind: Kind,
    /// For `theme` packs: the same format as `theme/tokens.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub theme: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub search: Option<SearchPack>,
}

impl Pack {
    /// Parse a pack and check everything in it. Nothing is written anywhere.
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err(format!("the pack is larger than {} KB", MAX_BYTES / 1024));
        }
        let pack: Self = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        pack.validate()?;
        Ok(pack)
    }

    fn validate(&self) -> Result<(), String> {
        let id_ok = !self.id.is_empty()
            && self.id.len() <= 64
            && self
                .id
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            && !self.id.starts_with('-');
        if !id_ok {
            return Err(format!(
                "\"{}\" is not a valid id; use lowercase letters, digits and -",
                self.id
            ));
        }
        if self.name.trim().is_empty() || self.version.trim().is_empty() {
            return Err("name and version must not be empty".to_owned());
        }
        match self.kind {
            Kind::Theme => {
                if self.search.is_some() {
                    return Err("a theme pack must not have a \"search\" part".to_owned());
                }
                Tokens::from_json(&self.theme_text()?).map_err(|e| format!("theme: {e}"))?;
            }
            Kind::Search => {
                if self.theme.is_some() {
                    return Err("a search pack must not have a \"theme\" part".to_owned());
                }
                let search = self
                    .search
                    .as_ref()
                    .ok_or("a search pack needs a \"search\" part")?;
                check_search_url(&search.url)?;
            }
        }
        Ok(())
    }

    /// The theme part as the text of a tokens file.
    fn theme_text(&self) -> Result<String, String> {
        let theme = self
            .theme
            .as_ref()
            .ok_or("a theme pack needs a \"theme\" part")?;
        Ok(serde_json::to_string_pretty(theme).map_err(|e| e.to_string())? + "\n")
    }

    /// The file this pack is written to, and the text to write there, when it is used.
    fn active_file(
        &self,
        theme_path: &Path,
        search_path: &Path,
    ) -> Result<(PathBuf, String), String> {
        Ok(match self.kind {
            Kind::Theme => (theme_path.to_owned(), self.theme_text()?),
            Kind::Search => {
                let search = self.search.as_ref().ok_or("missing search part")?;
                let text = serde_json::to_string_pretty(search).map_err(|e| e.to_string())?;
                (search_path.to_owned(), text + "\n")
            }
        })
    }
}

fn check_search_url(template: &str) -> Result<(), String> {
    if !template.contains("{query}") {
        return Err(format!(
            "the search url must contain {{query}}: \"{template}\""
        ));
    }
    let url = Url::parse(&template.replace("{query}", "test"))
        .map_err(|e| format!("the search url \"{template}\" is not a valid address: {e}"))?;
    if !matches!(url.scheme(), "https" | "http") {
        return Err(format!(
            "the search url must start with https://: \"{template}\""
        ));
    }
    Ok(())
}

/// Check a pack and save it in `dir`. Returns the pack and whether it replaced one.
pub fn install(bytes: &[u8], dir: &Path) -> Result<(Pack, bool), String> {
    let pack = Pack::parse(bytes)?;
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let path = dir.join(format!("{}{EXTENSION}", pack.id));
    let replaced = path.exists();
    write_file(&path, bytes)?;
    Ok((pack, replaced))
}

/// Every installed pack in `dir`, sorted by id. Broken files are reported, not skipped.
pub fn list(dir: &Path) -> Vec<Result<Pack, String>> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.to_string_lossy().ends_with(EXTENSION))
        .collect();
    paths.sort();
    paths
        .iter()
        .map(|p| load(p).map_err(|e| format!("{}: {e}", p.display())))
        .collect()
}

fn load(path: &Path) -> Result<Pack, String> {
    let bytes = std::fs::read(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    Pack::parse(&bytes)
}

fn installed_path(id: &str, dir: &Path) -> Result<PathBuf, String> {
    let path = dir.join(format!("{id}{EXTENSION}"));
    // An id with a slash or dots would not match an installed file name anyway, but check
    // so `use ../x` can never reach outside the folder.
    if id.contains(['/', '\\', '.']) || !path.exists() {
        return Err(format!("no pack \"{id}\" is installed; see `plugin list`"));
    }
    Ok(path)
}

/// Make an installed pack the active one. The file it replaces is kept once, as
/// `<name>.backup.json`, so the look or engine from before any pack can be restored.
/// Returns the file that was written.
pub fn use_pack(
    id: &str,
    dir: &Path,
    theme_path: &Path,
    search_path: &Path,
) -> Result<PathBuf, String> {
    let pack = load(&installed_path(id, dir)?)?;
    let (target, text) = pack.active_file(theme_path, search_path)?;
    let backup = target.with_extension("backup.json");
    if target.exists() && !backup.exists() {
        std::fs::copy(&target, &backup)
            .map_err(|e| format!("cannot back up {}: {e}", target.display()))?;
    }
    write_file(&target, text.as_bytes())?;
    Ok(target)
}

pub fn remove(id: &str, dir: &Path) -> Result<(), String> {
    let path = installed_path(id, dir)?;
    std::fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {e}", path.display()))
}

/// Write through a temporary file, so the theme's live reload never sees half a file.
fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot write {}: {e}", path.display());
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let temp = path.with_extension("json.saving");
    std::fs::write(&temp, bytes).map_err(fail)?;
    if std::fs::rename(&temp, path).is_err() {
        // Windows can refuse the move while the browser has the file open; write in place.
        let _ = std::fs::remove_file(&temp);
        std::fs::write(path, bytes).map_err(fail)?;
    }
    Ok(())
}

/// Read a pack from a file, or download it from an `https://` address.
fn fetch(source: &str) -> Result<Vec<u8>, String> {
    if source.starts_with("https://") || source.starts_with("http://") {
        let url = Url::parse(source).map_err(|e| format!("\"{source}\" is not an address: {e}"))?;
        return download(url);
    }
    let path = Path::new(source);
    let size = std::fs::metadata(path)
        .map_err(|e| format!("cannot read {source}: {e}"))?
        .len();
    if size > MAX_BYTES as u64 {
        return Err(format!("{source} is larger than {} KB", MAX_BYTES / 1024));
    }
    std::fs::read(path).map_err(|e| format!("cannot read {source}: {e}"))
}

/// Download one small file over https, following a few redirects, with a time limit.
/// Uses the HTTP and TLS crates Servo already brings in, so it adds no new dependencies.
fn download(mut url: Url) -> Result<Vec<u8>, String> {
    use http_body_util::{BodyExt, Empty, Limited};
    use hyper::body::Bytes;
    use hyper_util::client::legacy::Client;
    use hyper_util::rt::TokioExecutor;

    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|e| e.to_string())?;
    runtime.block_on(async {
        let https = hyper_rustls::HttpsConnectorBuilder::new()
            .with_provider_and_webpki_roots(rustls::crypto::aws_lc_rs::default_provider())
            .map_err(|e| e.to_string())?
            .https_only()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new()).build::<_, Empty<Bytes>>(https);
        for _ in 0..5 {
            if url.scheme() != "https" {
                return Err(format!("only https:// addresses are allowed: {url}"));
            }
            let request = hyper::Request::get(url.as_str())
                .header("user-agent", "custom-browser-plugin")
                .body(Empty::new())
                .map_err(|e| e.to_string())?;
            let response = tokio::time::timeout(Duration::from_secs(30), client.request(request))
                .await
                .map_err(|_| format!("{url} took longer than 30 seconds"))?
                .map_err(|e| format!("cannot download {url}: {e}"))?;
            let status = response.status();
            if status.is_redirection() {
                let location = response
                    .headers()
                    .get(hyper::header::LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .ok_or_else(|| format!("{url} redirected without saying where"))?;
                url = url.join(location).map_err(|e| e.to_string())?;
                continue;
            }
            if !status.is_success() {
                return Err(format!("{url} answered {status}"));
            }
            let body = Limited::new(response.into_body(), MAX_BYTES);
            let bytes = tokio::time::timeout(Duration::from_secs(30), body.collect())
                .await
                .map_err(|_| format!("{url} took longer than 30 seconds"))?
                .map_err(|e| format!("cannot download {url}: {e}"))?
                .to_bytes();
            return Ok(bytes.to_vec());
        }
        Err(format!("{url} redirected too many times"))
    })
}

const USAGE: &str = "\
Plugin packs (themes and search engines). See docs/plugins.md.

  plugin list                      show installed packs
  plugin install <file or https>   check a .plugin.json and install it
  plugin use <id>                  make a pack active (theme or search engine)
  plugin remove <id>               delete an installed pack";

/// Run `plugin ...` if that is what the command line asks for; `None` means start the
/// browser as usual.
pub fn run_command() -> Option<ExitCode> {
    let mut args = std::env::args().skip(1);
    if args.next().as_deref() != Some("plugin") {
        return None;
    }
    let command = args.next().unwrap_or_default();
    let arg = args.next();
    let dir = plugins_dir();
    let result = match (command.as_str(), arg.as_deref()) {
        ("list", None) => {
            let packs = list(&dir);
            if packs.is_empty() {
                println!("No packs installed in {}.", dir.display());
            }
            for pack in packs {
                match pack {
                    Ok(p) => println!(
                        "{:<20} {:<7} {:<8} {}",
                        p.id,
                        kind_name(p.kind),
                        p.version,
                        p.name
                    ),
                    Err(e) => println!("broken: {e}"),
                }
            }
            Ok(())
        }
        ("install", Some(source)) => {
            fetch(source)
                .and_then(|bytes| install(&bytes, &dir))
                .map(|(pack, replaced)| {
                    let verb = if replaced { "Updated" } else { "Installed" };
                    println!(
                        "{verb} {} {} ({} pack). Run `plugin use {}` to turn it on.",
                        pack.name,
                        pack.version,
                        kind_name(pack.kind),
                        pack.id
                    );
                })
        }
        ("use", Some(id)) => {
            use_pack(id, &dir, &crate::theme::tokens_path(), &search_path()).map(|path| {
                println!("Turned on {id} by writing {}.", path.display());
                println!("Themes change in a running browser right away; search engines at the next start.");
            })
        }
        ("remove", Some(id)) => remove(id, &dir).map(|()| println!("Removed {id}.")),
        _ => {
            println!("{USAGE}");
            return Some(ExitCode::from(2));
        }
    };
    Some(match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("plugin: {err}");
            ExitCode::FAILURE
        }
    })
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Theme => "theme",
        Kind::Search => "search",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIDNIGHT: &str = include_str!("../docs/plugin-examples/midnight.plugin.json");
    const BRAVE: &str = include_str!("../docs/plugin-examples/brave-search.plugin.json");

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cb-plugins-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn examples_are_valid() {
        assert_eq!(Pack::parse(MIDNIGHT.as_bytes()).unwrap().kind, Kind::Theme);
        assert_eq!(Pack::parse(BRAVE.as_bytes()).unwrap().kind, Kind::Search);
    }

    #[test]
    fn bad_packs_are_refused() {
        let bad = [
            // id that could leave the folder
            r#"{"id":"../x","name":"X","version":"1","kind":"search","search":{"name":"X","url":"https://x.org/?q={query}"}}"#,
            // unknown field
            r#"{"id":"x","name":"X","version":"1","kind":"search","run":"rm -rf /","search":{"name":"X","url":"https://x.org/?q={query}"}}"#,
            // unknown kind
            r#"{"id":"x","name":"X","version":"1","kind":"script"}"#,
            // search url without {query}, and one that is not a web address
            r#"{"id":"x","name":"X","version":"1","kind":"search","search":{"name":"X","url":"https://x.org/"}}"#,
            r#"{"id":"x","name":"X","version":"1","kind":"search","search":{"name":"X","url":"file:///{query}"}}"#,
            // theme with a bad colour, and a theme pack carrying a search part
            r#"{"id":"x","name":"X","version":"1","kind":"theme","theme":{"color":{"accent":"red"}}}"#,
            r#"{"id":"x","name":"X","version":"1","kind":"theme","theme":{},"search":{"name":"X","url":"https://x.org/?q={query}"}}"#,
        ];
        for text in bad {
            assert!(Pack::parse(text.as_bytes()).is_err(), "accepted: {text}");
        }
        assert!(Pack::parse(&vec![b' '; MAX_BYTES + 1]).is_err());
    }

    #[test]
    fn install_use_remove() {
        let root = temp_dir("roundtrip");
        let dir = root.join("plugins");
        let theme = root.join("theme/tokens.json");
        let search = root.join("settings/search.json");
        std::fs::create_dir_all(theme.parent().unwrap()).unwrap();
        std::fs::write(&theme, "{}\n").unwrap();

        let (pack, replaced) = install(MIDNIGHT.as_bytes(), &dir).unwrap();
        assert!(!replaced);
        assert!(install(MIDNIGHT.as_bytes(), &dir).unwrap().1);
        install(BRAVE.as_bytes(), &dir).unwrap();
        let ids: Vec<String> = list(&dir).into_iter().map(|p| p.unwrap().id).collect();
        assert_eq!(ids, ["brave-search", "midnight"]);

        assert_eq!(use_pack(&pack.id, &dir, &theme, &search).unwrap(), theme);
        let written = std::fs::read_to_string(&theme).unwrap();
        assert_eq!(
            Tokens::from_json(&written)
                .unwrap()
                .color
                .accent
                .to_string(),
            "#a78bfa"
        );
        assert_eq!(
            std::fs::read_to_string(root.join("theme/tokens.backup.json")).unwrap(),
            "{}\n"
        );

        use_pack("brave-search", &dir, &theme, &search).unwrap();
        let written: SearchPack =
            serde_json::from_str(&std::fs::read_to_string(&search).unwrap()).unwrap();
        assert_eq!(written.name, "Brave Search");

        assert!(use_pack("../theme/tokens", &dir, &theme, &search).is_err());
        remove("midnight", &dir).unwrap();
        assert!(remove("midnight", &dir).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}

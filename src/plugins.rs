//! Plugins, stage 1: data-only "packs" (see `docs/plugins.md`).
//!
//! A pack is one JSON file (`<id>.plugin.json`) that supplies data for something the
//! browser already reads: a `theme` pack holds design tokens, a `search` pack holds a search
//! engine address, a `backdrop` pack says where the app background picture comes from
//! (such as your Wallpaper Engine wallpaper, see [`crate::backdrop`]). Packs never run code. They are installed into the `plugins/` folder by
//! the `plugin` command, and "using" one copies its data into `theme/tokens.json` or
//! `settings/search.json`, so the running browser needs no plugin code at all yet.
//!
//! ```text
//! cargo run -- plugin list
//! cargo run -- plugin search [words]
//! cargo run -- plugin install <id, file or https:// address>
//! cargo run -- plugin update
//! cargo run -- plugin use <id>
//! cargo run -- plugin remove <id>
//! ```
//!
//! Installing by id goes through the catalog, see [`crate::catalog`].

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

/// The folder installed packs live in.
pub fn plugins_dir() -> PathBuf {
    std::env::var_os(DIR_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_DIR))
}

/// Which part of the browser a pack feeds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Theme,
    Search,
    Backdrop,
    /// The list of note apps the Export button can send to (see `docs/note-export.md`).
    Notes,
    /// A Windhawk mod for the window frame (see `docs/windhawk.md`).
    Windhawk,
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
    /// For `backdrop` packs: the same format as `settings/backdrop.json`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<crate::backdrop::Settings>,
    /// For `notes` packs: the note apps to export to, see [`crate::notes::NotesPack`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<serde_json::Value>,
    /// For `windhawk` packs: the mod's C++ source, to be installed in Windhawk.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windhawk: Option<WindhawkPack>,
}

/// The text of a Windhawk mod.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindhawkPack {
    pub source: String,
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
        if !valid_id(&self.id) {
            return Err(format!(
                "\"{}\" is not a valid id; use lowercase letters, digits and -",
                self.id
            ));
        }
        if self.name.trim().is_empty() || self.version.trim().is_empty() {
            return Err("name and version must not be empty".to_owned());
        }
        let parts = [
            ("theme", self.theme.is_some(), Kind::Theme),
            ("search", self.search.is_some(), Kind::Search),
            ("backdrop", self.backdrop.is_some(), Kind::Backdrop),
        ];
        for (part, present, kind) in parts {
            // A theme may also carry a background (a wallpaper theme), so custom themes
            // can remember the background they were made with.
            let theme_background = part == "backdrop" && self.kind == Kind::Theme;
            if present && kind != self.kind && !theme_background {
                return Err(format!(
                    "a {} pack must not have a \"{part}\" part",
                    kind_name(self.kind)
                ));
            }
        }
        match self.kind {
            _ if self.kind != Kind::Windhawk && self.windhawk.is_some() => {
                return Err("only a windhawk pack can have a \"windhawk\" part".to_owned());
            }
            Kind::Windhawk => {
                if self.theme.is_some()
                    || self.search.is_some()
                    || self.backdrop.is_some()
                    || self.notes.is_some()
                {
                    return Err("a windhawk pack must only have a \"windhawk\" part".to_owned());
                }
                let source = &self
                    .windhawk
                    .as_ref()
                    .ok_or("a windhawk pack needs a \"windhawk\" part")?
                    .source;
                if !source.contains("==WindhawkMod==") || !source.contains("Wh_ModInit") {
                    return Err("windhawk: the source is not a Windhawk mod".to_owned());
                }
            }
            _ if self.kind != Kind::Notes && self.notes.is_some() => {
                return Err("only a notes pack can have a \"notes\" part".to_owned());
            }
            Kind::Notes => {
                if self.theme.is_some() || self.search.is_some() {
                    return Err("a notes pack must only have a \"notes\" part".to_owned());
                }
                let notes = self
                    .notes
                    .as_ref()
                    .ok_or("a notes pack needs a \"notes\" part")?;
                crate::notes::NotesPack::from_value(notes).map_err(|e| format!("notes: {e}"))?;
            }
            Kind::Theme => {
                Tokens::from_json(&self.theme_text()?).map_err(|e| format!("theme: {e}"))?;
                if let Some(backdrop) = &self.backdrop {
                    crate::backdrop::Settings::parse(&backdrop.to_file_text())?;
                }
            }
            Kind::Backdrop => {
                let backdrop = self
                    .backdrop
                    .as_ref()
                    .ok_or("a backdrop pack needs a \"backdrop\" part")?;
                crate::backdrop::Settings::parse(&backdrop.to_file_text())?;
            }
            Kind::Search => {
                let search = self
                    .search
                    .as_ref()
                    .ok_or("a search pack needs a \"search\" part")?;
                crate::search::UrlTemplate::new(&search.name, &search.url)?;
            }
        }
        Ok(())
    }

    /// The theme part as the text of a tokens file.
    pub fn theme_text(&self) -> Result<String, String> {
        let theme = self
            .theme
            .as_ref()
            .ok_or("a theme pack needs a \"theme\" part")?;
        Ok(serde_json::to_string_pretty(theme).map_err(|e| e.to_string())? + "\n")
    }

    /// The file this pack is written to, and the text to write there, when it is used.
    /// A notes pack is read straight from the plugins folder, so it has none.
    fn active_file(
        &self,
        theme_path: &Path,
        search_path: &Path,
    ) -> Result<Option<(PathBuf, String)>, String> {
        Ok(Some(match self.kind {
            Kind::Notes | Kind::Windhawk => return Ok(None),
            Kind::Theme => (theme_path.to_owned(), self.theme_text()?),
            Kind::Search => {
                let search = self.search.as_ref().ok_or("missing search part")?;
                let text = serde_json::to_string_pretty(search).map_err(|e| e.to_string())?;
                (search_path.to_owned(), text + "\n")
            }
            Kind::Backdrop => {
                let backdrop = self.backdrop.as_ref().ok_or("missing backdrop part")?;
                (backdrop_path(search_path), backdrop.to_file_text())
            }
        }))
    }
}

/// The backdrop settings file that goes with a search settings file: the one in the
/// `CUSTOM_BROWSER_BACKDROP` environment variable, or `backdrop.json` next to it.
pub fn backdrop_path(search_path: &Path) -> PathBuf {
    std::env::var_os(crate::backdrop::PATH_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| search_path.with_file_name("backdrop.json"))
}

/// Turn a backdrop pack off again: the background goes back to the theme's colours.
pub fn turn_off(id: &str, dir: &Path, search_path: &Path) -> Result<(), String> {
    let mut active = Active::load(dir);
    if active.backdrop.as_deref() == Some(id) {
        crate::backdrop::Settings::default().save(&backdrop_path(search_path))?;
        active.backdrop = None;
        active.save(dir)?;
    }
    Ok(())
}

/// Whether `id` is a valid pack id: lowercase letters, digits and `-`, so it is always a
/// plain file name.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !id.starts_with('-')
}

/// Which installed packs are turned on, kept in `plugins/active.json` so the Plugins panel
/// can show them and `plugin update` can turn a new version on again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Active {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub search: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backdrop: Option<String>,
    pub notes: Option<String>,
    pub windhawk: Option<String>,
}

impl Active {
    fn path(dir: &Path) -> PathBuf {
        dir.join("active.json")
    }

    /// What is turned on; nothing if the file is missing or broken.
    pub fn load(dir: &Path) -> Self {
        std::fs::read(Self::path(dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, dir: &Path) -> Result<(), String> {
        let text = serde_json::to_string_pretty(self).map_err(|e| e.to_string())? + "\n";
        write_file(&Self::path(dir), text.as_bytes())
    }

    pub fn is_active(&self, id: &str) -> bool {
        [
            &self.theme,
            &self.search,
            &self.backdrop,
            &self.notes,
            &self.windhawk,
        ]
        .iter()
        .any(|slot| slot.as_deref() == Some(id))
    }

    pub fn slot(&mut self, kind: Kind) -> &mut Option<String> {
        match kind {
            Kind::Theme => &mut self.theme,
            Kind::Search => &mut self.search,
            Kind::Backdrop => &mut self.backdrop,
            Kind::Notes => &mut self.notes,
            Kind::Windhawk => &mut self.windhawk,
        }
    }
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

pub fn load(path: &Path) -> Result<Pack, String> {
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
    let path = installed_path(id, dir)?;
    let pack = load(&path)?;
    let target = match pack.active_file(theme_path, search_path)? {
        Some((target, text)) => {
            let backup = target.with_extension("backup.json");
            if target.exists() && !backup.exists() {
                std::fs::copy(&target, &backup)
                    .map_err(|e| format!("cannot back up {}: {e}", target.display()))?;
            }
            write_file(&target, text.as_bytes())?;
            // A theme that carries a background sets it too.
            if let (Kind::Theme, Some(backdrop)) = (pack.kind, &pack.backdrop) {
                write_file(
                    &backdrop_path(search_path),
                    backdrop.to_file_text().as_bytes(),
                )?;
            }
            target
        }
        None => match &pack.windhawk {
            // Windhawk mods are installed by the user in Windhawk, so only save the file.
            Some(w) => {
                let target = dir.join("windhawk").join(format!("{}.wh.cpp", pack.id));
                write_file(&target, w.source.as_bytes())?;
                target
            }
            None => path,
        },
    };
    let mut active = Active::load(dir);
    *active.slot(pack.kind) = Some(pack.id);
    active.save(dir)?;
    Ok(target)
}

/// Delete an installed pack. The look or engine it set stays until another is chosen.
pub fn remove(id: &str, dir: &Path) -> Result<(), String> {
    let path = installed_path(id, dir)?;
    std::fs::remove_file(&path).map_err(|e| format!("cannot remove {}: {e}", path.display()))?;
    let mut active = Active::load(dir);
    if active.is_active(id) {
        for kind in [
            Kind::Theme,
            Kind::Search,
            Kind::Backdrop,
            Kind::Notes,
            Kind::Windhawk,
        ] {
            if active.slot(kind).as_deref() == Some(id) {
                *active.slot(kind) = None;
            }
        }
        active.save(dir)?;
    }
    Ok(())
}

/// Write through a temporary file, so the theme's live reload never sees half a file.
pub fn write_file(path: &Path, bytes: &[u8]) -> Result<(), String> {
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
pub fn fetch(source: &str) -> Result<Vec<u8>, String> {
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
Plugin packs (themes, search engines and note export). See docs/plugins.md.

  plugin list                      show installed packs
  plugin search [words]            show the packs in the catalog
  plugin install <id>              install a pack from the catalog
  plugin install <file or https>   check a .plugin.json and install it
  plugin update                    install newer versions from the catalog
  plugin use <id>                  make a pack active (theme, search engine, notes or Windhawk mod)
  plugin remove <id>               delete an installed pack

The catalog is set in settings/plugins.json (now: {catalog}).";

/// Run `plugin ...` if that is what the command line asks for; `None` means start the
/// browser as usual.
pub fn run_command() -> Option<ExitCode> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("plugin") => {}
        Some("backdrop") if args.next().as_deref() == Some("check") => {
            return Some(crate::backdrop::check_command());
        }
        _ => return None,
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
        ("search", words) => search_command(words.unwrap_or(""), &dir),
        ("update", None) => update_command(&dir),
        // A bare id that is not a file here means "from the catalog".
        ("install", Some(id)) if valid_id(id) && !Path::new(id).exists() => {
            install_from_catalog(id, &dir)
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
        ("use", Some(id)) => use_pack(
            id,
            &dir,
            &crate::theme::tokens_path(),
            &crate::search::settings_path(),
        )
        .map(|path| {
            if path.to_string_lossy().ends_with(EXTENSION) {
                println!("Turned on {id}. Its button shows the next time the browser starts.");
            } else {
                println!("Turned on {id} by writing {}.", path.display());
                println!(
                    "Themes change in a running browser right away; search engines at the next start."
                );
            }
        }),
        ("remove", Some(id)) => remove(id, &dir).map(|()| println!("Removed {id}.")),
        _ => {
            println!(
                "{}",
                USAGE.replace("{catalog}", &crate::catalog::catalog_source())
            );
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

pub fn install_from_catalog(id: &str, dir: &Path) -> Result<(), String> {
    let source = crate::catalog::catalog_source();
    let catalog = crate::catalog::load(&source)?;
    let Some(entry) = catalog.find(id) else {
        if let Some(planned) = catalog.planned.iter().find(|p| p.id == id) {
            return Err(format!("{} is planned but not built yet", planned.name));
        }
        return Err(format!(
            "\"{id}\" is not in the catalog ({source}); see `plugin search`"
        ));
    };
    let pack = crate::catalog::install_entry(entry, &source, dir)?;
    println!(
        "Installed {} {} ({} pack, fingerprint checked). Run `plugin use {}` to turn it on.",
        pack.name,
        pack.version,
        kind_name(pack.kind),
        pack.id
    );
    Ok(())
}

fn search_command(words: &str, dir: &Path) -> Result<(), String> {
    let source = crate::catalog::catalog_source();
    let catalog = crate::catalog::load(&source)?;
    let installed: Vec<Pack> = list(dir).into_iter().flatten().collect();
    let words = words.to_lowercase();
    let matches = |text: &str| text.to_lowercase().contains(&words);
    println!("Catalog: {source}");
    for e in &catalog.packs {
        if matches(&e.id) || matches(&e.name) || matches(&e.description) {
            let mark = match installed.iter().find(|p| p.id == e.id) {
                Some(p) if crate::catalog::newer(&e.version, &p.version) => "update",
                Some(_) => "installed",
                None => "",
            };
            println!(
                "{:<20} {:<7} {:<8} {:<10} {}",
                e.id,
                kind_name(e.kind),
                e.version,
                mark,
                e.name
            );
        }
    }
    for p in &catalog.planned {
        if matches(&p.id) || matches(&p.name) || matches(&p.description) {
            println!("{:<20} planned  {}", p.id, p.name);
        }
    }
    Ok(())
}

fn update_command(dir: &Path) -> Result<(), String> {
    let source = crate::catalog::catalog_source();
    let catalog = crate::catalog::load(&source)?;
    let done = crate::catalog::update_all(
        &catalog,
        &source,
        dir,
        &crate::theme::tokens_path(),
        &crate::search::settings_path(),
    )?;
    if done.is_empty() {
        println!("Everything is up to date.");
    }
    for line in done {
        println!("Updated {line}");
    }
    Ok(())
}

pub fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Theme => "theme",
        Kind::Search => "search",
        Kind::Backdrop => "backdrop",
        Kind::Notes => "notes",
        Kind::Windhawk => "windhawk",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIDNIGHT: &str = include_str!("../catalog/packs/midnight.plugin.json");
    const BRAVE: &str = include_str!("../catalog/packs/brave-search.plugin.json");
    const WALLPAPER_ENGINE: &str = include_str!("../catalog/packs/wallpaper-engine.plugin.json");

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
        assert_eq!(
            Pack::parse(WALLPAPER_ENGINE.as_bytes()).unwrap().kind,
            Kind::Backdrop
        );
    }

    #[test]
    fn windhawk_pack_is_valid_and_saved_for_the_user() {
        const WINDHAWK: &str = include_str!("../catalog/packs/windhawk-frame.plugin.json");
        assert_eq!(
            Pack::parse(WINDHAWK.as_bytes()).unwrap().kind,
            Kind::Windhawk
        );
        // the pack carries exactly the mod file in windhawk/
        let mod_file = include_str!("../windhawk/custom-browser-frame.wh.cpp");
        let pack = Pack::parse(WINDHAWK.as_bytes()).unwrap();
        assert_eq!(pack.windhawk.unwrap().source, mod_file);
        let dir = temp_dir("windhawk");
        install(WINDHAWK.as_bytes(), &dir).unwrap();
        let target = use_pack(
            "windhawk-frame",
            &dir,
            &dir.join("t.json"),
            &dir.join("s.json"),
        )
        .unwrap();
        assert_eq!(std::fs::read_to_string(target).unwrap(), mod_file);
        assert!(Pack::parse(br#"{"id":"x","name":"X","version":"1","kind":"windhawk","windhawk":{"source":"hi"}}"#).is_err());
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
            // backdrop with an unknown source, or a picture source without a picture
            r#"{"id":"x","name":"X","version":"1","kind":"backdrop","backdrop":{"source":"steam"}}"#,
            r#"{"id":"x","name":"X","version":"1","kind":"backdrop","backdrop":{"source":"image"}}"#,
            r#"{"id":"x","name":"X","version":"1","kind":"backdrop"}"#,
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

        install(WALLPAPER_ENGINE.as_bytes(), &dir).unwrap();
        let backdrop = root.join("settings/backdrop.json");
        if std::env::var_os(crate::backdrop::PATH_ENV).is_none() {
            assert_eq!(
                use_pack("wallpaper-engine", &dir, &theme, &search).unwrap(),
                backdrop
            );
            let settings = crate::backdrop::Settings::load(&backdrop).unwrap();
            assert_eq!(settings.source, crate::backdrop::Source::WallpaperEngine);
            assert!(Active::load(&dir).is_active("wallpaper-engine"));
            turn_off("wallpaper-engine", &dir, &search).unwrap();
            let settings = crate::backdrop::Settings::load(&backdrop).unwrap();
            assert_eq!(settings.source, crate::backdrop::Source::None);
            assert!(!Active::load(&dir).is_active("wallpaper-engine"));
        }

        assert!(use_pack("../theme/tokens", &dir, &theme, &search).is_err());
        remove("midnight", &dir).unwrap();
        assert!(remove("midnight", &dir).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}

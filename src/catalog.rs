//! Plugins, stage 2: the catalog (see `docs/plugins.md`).
//!
//! The catalog is one `catalog.json` file that lists packs: id, name, kind, version, where
//! to get the pack file and its SHA-256 fingerprint. It lives in this repository's
//! `catalog/` folder for now. The file it reads is set in `settings/plugins.json` (or the
//! `CUSTOM_BROWSER_CATALOG` environment variable) and can be a path or an `https://`
//! address, so the same catalog can later be read straight from GitHub. Pack addresses in
//! the catalog are relative to the catalog itself, so moving the folder changes nothing.
//!
//! Nothing here runs in the background: the catalog is read when you ask for it.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use url::Url;

use crate::plugins::{self, Active, Kind, Pack};

/// Environment variable that names a different catalog (a path or an https address).
pub const CATALOG_ENV: &str = "CUSTOM_BROWSER_CATALOG";
/// Environment variable that points at a different plugin settings file.
pub const SETTINGS_ENV: &str = "CUSTOM_BROWSER_PLUGIN_SETTINGS";
/// Where the plugin settings are kept when [`SETTINGS_ENV`] is not set.
pub const DEFAULT_SETTINGS: &str = "settings/plugins.json";
/// The catalog used when neither the settings file nor the environment names one.
pub const DEFAULT_CATALOG: &str = "catalog/catalog.json";

/// The contents of `settings/plugins.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Settings {
    /// A path (relative to the folder you run the browser from) or an https address.
    catalog: String,
}

/// Where the catalog is: the environment variable, then the settings file, then the
/// built-in default.
pub fn catalog_source() -> String {
    if let Some(source) = std::env::var_os(CATALOG_ENV) {
        return source.to_string_lossy().into_owned();
    }
    let path = std::env::var_os(SETTINGS_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_SETTINGS));
    std::fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
        .map(|s| s.catalog)
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| DEFAULT_CATALOG.to_owned())
}

/// One pack in the catalog.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub id: String,
    pub name: String,
    pub kind: Kind,
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub author: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
    /// The pack file: relative to the catalog, or a full `https://` address.
    pub url: String,
    /// SHA-256 of the pack file, as 64 lowercase hex digits.
    pub sha256: String,
}

/// A plugin that is planned but not built yet. Shown so the catalog says what is coming;
/// it cannot be installed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Planned {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub description: String,
}

/// The contents of `catalog.json`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Catalog {
    pub packs: Vec<Entry>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub planned: Vec<Planned>,
}

impl Catalog {
    pub fn parse(bytes: &[u8]) -> Result<Self, String> {
        let catalog: Self = serde_json::from_slice(bytes).map_err(|e| format!("catalog: {e}"))?;
        let mut ids = std::collections::HashSet::new();
        for entry in &catalog.packs {
            if !plugins::valid_id(&entry.id) {
                return Err(format!("catalog: \"{}\" is not a valid id", entry.id));
            }
            if !ids.insert(entry.id.as_str()) {
                return Err(format!("catalog: \"{}\" is listed twice", entry.id));
            }
            let hex_ok = entry.sha256.len() == 64
                && entry
                    .sha256
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
            if !hex_ok {
                return Err(format!(
                    "catalog: the sha256 of \"{}\" must be 64 lowercase hex digits",
                    entry.id
                ));
            }
        }
        Ok(catalog)
    }

    pub fn find(&self, id: &str) -> Option<&Entry> {
        self.packs.iter().find(|e| e.id == id)
    }
}

/// Read the catalog from a path or an https address.
pub fn load(source: &str) -> Result<Catalog, String> {
    Catalog::parse(&plugins::fetch(source)?)
}

/// Where a catalog entry's pack file is: a full https address is used as it is; anything
/// else is relative to the catalog.
pub fn resolve(source: &str, url: &str) -> Result<String, String> {
    if url.contains("://") {
        return if url.starts_with("https://") {
            Ok(url.to_owned())
        } else {
            Err(format!("only https:// pack addresses are allowed: {url}"))
        };
    }
    if source.starts_with("https://") {
        let base = Url::parse(source).map_err(|e| format!("\"{source}\": {e}"))?;
        return Ok(base.join(url).map_err(|e| e.to_string())?.to_string());
    }
    if Path::new(url).is_absolute() {
        return Err(format!("pack paths in a catalog must be relative: {url}"));
    }
    let dir = Path::new(source).parent().unwrap_or(Path::new(""));
    Ok(dir.join(url).to_string_lossy().into_owned())
}

/// SHA-256 of some bytes, as lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// Download a catalog entry, check its fingerprint and contents, and install it in `dir`.
pub fn install_entry(entry: &Entry, source: &str, dir: &Path) -> Result<Pack, String> {
    let bytes = plugins::fetch(&resolve(source, &entry.url)?)?;
    let actual = sha256_hex(&bytes);
    if actual != entry.sha256 {
        return Err(format!(
            "the file for \"{}\" does not match the catalog's fingerprint, so it was not \
             installed (expected {}, got {actual})",
            entry.id, entry.sha256
        ));
    }
    let pack = Pack::parse(&bytes)?;
    if pack.id != entry.id || pack.kind != entry.kind || pack.version != entry.version {
        return Err(format!(
            "the file for \"{}\" says it is {} {} ({}), not what the catalog lists",
            entry.id,
            pack.id,
            pack.version,
            plugins::kind_name(pack.kind)
        ));
    }
    plugins::install(&bytes, dir)?;
    Ok(pack)
}

/// Whether version `a` is newer than `b`, comparing dot-separated numbers ("1.10" > "1.9").
/// Parts that are not numbers are compared as text.
pub fn newer(a: &str, b: &str) -> bool {
    let parts = |v: &str| -> Vec<(u64, String)> {
        v.split(['.', '-', '+'])
            .map(|p| (p.parse().unwrap_or(0), p.to_owned()))
            .collect()
    };
    parts(a) > parts(b)
}

/// The catalog entries that are newer than the installed packs, in catalog order.
pub fn available_updates<'a>(catalog: &'a Catalog, installed: &[Pack]) -> Vec<&'a Entry> {
    catalog
        .packs
        .iter()
        .filter(|e| {
            installed
                .iter()
                .any(|p| p.id == e.id && newer(&e.version, &p.version))
        })
        .collect()
}

/// Install every update. Packs that are in use are turned on again, so a new version of
/// the active theme shows up at once. Returns one line per pack updated.
pub fn update_all(
    catalog: &Catalog,
    source: &str,
    dir: &Path,
    theme_path: &Path,
    search_path: &Path,
) -> Result<Vec<String>, String> {
    let installed: Vec<Pack> = plugins::list(dir).into_iter().flatten().collect();
    let active = Active::load(dir);
    let mut done = Vec::new();
    for entry in available_updates(catalog, &installed) {
        let old = installed
            .iter()
            .find(|p| p.id == entry.id)
            .map(|p| p.version.clone())
            .unwrap_or_default();
        install_entry(entry, source, dir)?;
        if active.is_active(&entry.id) {
            plugins::use_pack(&entry.id, dir, theme_path, search_path)?;
        }
        done.push(format!("{} {old} -> {}", entry.name, entry.version));
    }
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CATALOG: &str = include_str!("../catalog/catalog.json");

    #[test]
    fn repository_catalog_is_valid_and_fingerprints_match() {
        let catalog = Catalog::parse(CATALOG.as_bytes()).unwrap();
        assert!(!catalog.packs.is_empty());
        let source = concat!(env!("CARGO_MANIFEST_DIR"), "/catalog/catalog.json");
        for entry in &catalog.packs {
            let path = resolve(source, &entry.url).unwrap();
            let bytes = std::fs::read(&path).unwrap();
            assert_eq!(
                sha256_hex(&bytes),
                entry.sha256,
                "{path} changed; put its new sha256 in catalog/catalog.json"
            );
            let pack = Pack::parse(&bytes).unwrap();
            assert_eq!(
                (&pack.id, pack.kind, &pack.version, &pack.name),
                (&entry.id, entry.kind, &entry.version, &entry.name),
                "catalog entry and pack file disagree for {}",
                entry.id
            );
        }
    }

    #[test]
    fn versions_compare_as_numbers() {
        assert!(newer("1.10.0", "1.9.0"));
        assert!(newer("2", "1.9"));
        assert!(newer("1.0.1", "1.0"));
        assert!(!newer("1.0.0", "1.0.0"));
        assert!(!newer("0.9", "1.0"));
    }

    #[test]
    fn resolving_pack_addresses() {
        assert_eq!(
            resolve(
                "https://raw.githubusercontent.com/a/b/main/catalog/catalog.json",
                "packs/x.plugin.json"
            )
            .unwrap(),
            "https://raw.githubusercontent.com/a/b/main/catalog/packs/x.plugin.json"
        );
        assert_eq!(
            resolve("catalog/catalog.json", "https://x.org/p.json").unwrap(),
            "https://x.org/p.json"
        );
        assert!(resolve("catalog/catalog.json", "http://x.org/p.json").is_err());
        assert!(resolve("catalog/catalog.json", "file:///etc/passwd").is_err());
        let local = resolve("catalog/catalog.json", "packs/x.plugin.json").unwrap();
        assert_eq!(Path::new(&local), Path::new("catalog/packs/x.plugin.json"));
    }

    #[test]
    fn bad_catalogs_are_refused() {
        let entry = |id: &str, sha: &str| {
            format!(
                r#"{{"id":"{id}","name":"X","kind":"theme","version":"1","url":"x","sha256":"{sha}"}}"#
            )
        };
        let good_sha = "0".repeat(64);
        let bad = [
            format!(r#"{{"packs":[{}]}}"#, entry("../x", &good_sha)),
            format!(r#"{{"packs":[{}]}}"#, entry("x", "abc")),
            format!(r#"{{"packs":[{}]}}"#, entry("x", &"A".repeat(64))),
            format!(
                r#"{{"packs":[{},{}]}}"#,
                entry("x", &good_sha),
                entry("x", &good_sha)
            ),
            r#"{"packs":[],"extra":1}"#.to_owned(),
        ];
        for text in bad {
            assert!(Catalog::parse(text.as_bytes()).is_err(), "accepted: {text}");
        }
    }

    #[test]
    fn install_checks_the_fingerprint_and_updates_active_packs() {
        let root = std::env::temp_dir().join(format!("cb-catalog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("cat")).unwrap();
        let dir = root.join("plugins");
        let theme = root.join("tokens.json");
        let search = root.join("search.json");
        let source = root.join("cat/catalog.json").to_string_lossy().into_owned();

        let pack_v = |v: &str, accent: &str| {
            format!(
                r#"{{"id":"t","name":"T","version":"{v}","kind":"theme","theme":{{"color":{{"accent":"{accent}"}}}}}}"#
            )
        };
        let write_catalog = |file: &str, v: &str, sha: &str| {
            let text = format!(
                r#"{{"packs":[{{"id":"t","name":"T","kind":"theme","version":"{v}","url":"{file}","sha256":"{sha}"}}]}}"#
            );
            Catalog::parse(text.as_bytes()).unwrap()
        };

        let v1 = pack_v("1.0.0", "#111111");
        std::fs::write(root.join("cat/t1.json"), &v1).unwrap();
        let wrong = write_catalog("t1.json", "1.0.0", &"0".repeat(64));
        let err = install_entry(&wrong.packs[0], &source, &dir).unwrap_err();
        assert!(err.contains("fingerprint"), "{err}");
        assert!(plugins::list(&dir).is_empty());

        let c1 = write_catalog("t1.json", "1.0.0", &sha256_hex(v1.as_bytes()));
        install_entry(&c1.packs[0], &source, &dir).unwrap();
        plugins::use_pack("t", &dir, &theme, &search).unwrap();
        assert!(Active::load(&dir).is_active("t"));

        let v2 = pack_v("1.1.0", "#222222");
        std::fs::write(root.join("cat/t2.json"), &v2).unwrap();
        let c2 = write_catalog("t2.json", "1.1.0", &sha256_hex(v2.as_bytes()));
        let installed: Vec<Pack> = plugins::list(&dir).into_iter().flatten().collect();
        assert_eq!(available_updates(&c2, &installed).len(), 1);
        let done = update_all(&c2, &source, &dir, &theme, &search).unwrap();
        assert_eq!(done, ["T 1.0.0 -> 1.1.0"]);
        assert!(std::fs::read_to_string(&theme).unwrap().contains("#222222"));
        let installed: Vec<Pack> = plugins::list(&dir).into_iter().flatten().collect();
        assert!(available_updates(&c2, &installed).is_empty());

        // A file that is not the version the catalog lists is refused.
        let c_mismatch = write_catalog("t1.json", "2.0.0", &sha256_hex(v1.as_bytes()));
        assert!(install_entry(&c_mismatch.packs[0], &source, &dir).is_err());
        let _ = std::fs::remove_dir_all(&root);
    }
}

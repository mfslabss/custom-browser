//! The encrypted vault file and the passwords in it (see `docs/password-manager.md`).
//!
//! The file is one binary blob:
//!
//! ```text
//! magic    8 bytes   "CBVAULT\0"
//! version  1 byte    1
//! kdf      1 byte    1 = Argon2id (version 0x13)
//! memory   4 bytes   Argon2 memory in KiB, little-endian
//! passes   4 bytes   Argon2 time cost
//! lanes    4 bytes   Argon2 parallelism
//! salt    16 bytes   random, new for each master password
//! nonce   24 bytes   random, new for every save
//! sealed   the rest  XChaCha20-Poly1305 ciphertext of the JSON contents, with its 16-byte tag
//! ```
//!
//! Everything before `sealed` is the header. It is passed to the cipher as associated data,
//! so changing a single bit anywhere in the file makes opening it fail.
//!
//! All the cryptography comes from the RustCrypto crates `argon2` and `chacha20poly1305`.
//! Nothing here invents its own.

use std::path::{Path, PathBuf};

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use serde::{Deserialize, Serialize};
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 8] = b"CBVAULT\0";
const FORMAT_VERSION: u8 = 1;
const KDF_ARGON2ID: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const KEY_LEN: usize = 32;
const HEADER_LEN: usize = 8 + 1 + 1 + 4 + 4 + 4 + SALT_LEN + NONCE_LEN;
const TAG_LEN: usize = 16;

/// The file name of the vault in the data folder.
pub const FILE_NAME: &str = "passwords.vault";

/// Where the vault lives: `data/passwords.vault`, or in the folder named by
/// `CUSTOM_BROWSER_DATA`.
pub fn vault_path() -> PathBuf {
    crate::store::data_dir().join(FILE_NAME)
}

/// How hard turning the master password into a key is. Higher means slower for the person
/// unlocking and, much more importantly, for anyone guessing master passwords.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KdfParams {
    pub memory_kib: u32,
    pub passes: u32,
    pub lanes: u32,
}

impl KdfParams {
    /// 64 MiB, 3 passes, 1 lane: the second recommended setting in RFC 9106, and above the
    /// OWASP minimum (19 MiB, 2 passes). Takes a fraction of a second on a normal computer.
    pub const DEFAULT: Self = Self {
        memory_kib: 64 * 1024,
        passes: 3,
        lanes: 1,
    };

    /// The lowest settings a vault file may ask for, so a file can't be made to open with
    /// near-zero work, and the highest, so a damaged file can't ask for all the memory.
    const MIN: Self = Self {
        memory_kib: 8 * 1024,
        passes: 1,
        lanes: 1,
    };
    const MAX: Self = Self {
        memory_kib: 1024 * 1024,
        passes: 32,
        lanes: 16,
    };

    fn check(self) -> Result<(), VaultError> {
        let ok = (Self::MIN.memory_kib..=Self::MAX.memory_kib).contains(&self.memory_kib)
            && (Self::MIN.passes..=Self::MAX.passes).contains(&self.passes)
            && (Self::MIN.lanes..=Self::MAX.lanes).contains(&self.lanes);
        if ok { Ok(()) } else { Err(VaultError::Damaged) }
    }
}

/// Why the vault could not be opened or saved. Messages never contain secrets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VaultError {
    /// The master password is wrong, or the file was changed or damaged. Authenticated
    /// encryption cannot tell these apart, on purpose.
    WrongPasswordOrDamaged,
    /// The file is not a vault, is cut short, or asks for impossible settings.
    Damaged,
    /// The file was made by a newer version of the browser.
    TooNew,
    Io(String),
    /// Something in the crypto libraries failed (for example, no OS randomness).
    Crypto(String),
}

impl std::fmt::Display for VaultError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::WrongPasswordOrDamaged => {
                f.write_str("Wrong master password, or the vault file was changed or damaged.")
            }
            Self::Damaged => f.write_str("The vault file is damaged or is not a vault."),
            Self::TooNew => f.write_str("The vault was saved by a newer version of the browser."),
            Self::Io(e) => write!(f, "{e}"),
            Self::Crypto(e) => write!(f, "{e}"),
        }
    }
}

/// One saved login.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Entry {
    pub id: u64,
    /// Where the login is used. For a web address this is its origin, such as
    /// `https://example.com`; logins are only offered on a page with exactly this origin.
    /// Anything else (an app name, an `android://` link) is kept as typed and never matches.
    pub site: String,
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub created: u64,
    #[serde(default)]
    pub updated: u64,
}

impl Entry {
    /// A new login. (`Entry` wipes itself when dropped, so it can't be built with
    /// `..Default::default()`.)
    pub fn new(site: String, username: String, password: String, notes: String) -> Self {
        Self {
            id: 0,
            site,
            username,
            password,
            notes,
            created: 0,
            updated: 0,
        }
    }
}

impl Drop for Entry {
    fn drop(&mut self) {
        self.site.zeroize();
        self.username.zeroize();
        self.password.zeroize();
        self.notes.zeroize();
    }
}

// Never print secrets, even in a debug log.
impl std::fmt::Debug for Entry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Entry")
            .field("id", &self.id)
            .field("site", &self.site)
            .finish_non_exhaustive()
    }
}

/// Settings kept inside the encrypted vault, so nobody can turn auto-lock off by editing a
/// plain file.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Settings {
    /// Lock after this many minutes without using the Passwords panel. 0 = never.
    pub auto_lock_minutes: u32,
    /// Empty the clipboard this many seconds after copying a password. 0 = never.
    pub clipboard_clear_seconds: u32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_lock_minutes: 5,
            clipboard_clear_seconds: 30,
        }
    }
}

/// What is encrypted: the JSON inside the vault.
#[derive(Default, Serialize, Deserialize)]
struct Contents {
    #[serde(default)]
    entries: Vec<Entry>,
    #[serde(default)]
    settings: Settings,
    #[serde(default)]
    next_id: u64,
}

/// An unlocked vault: the key and the logins, held in memory until it is locked (dropped).
pub struct Vault {
    path: PathBuf,
    key: Zeroizing<[u8; KEY_LEN]>,
    salt: [u8; SALT_LEN],
    params: KdfParams,
    pub entries: Vec<Entry>,
    pub settings: Settings,
    next_id: u64,
}

impl Drop for Vault {
    fn drop(&mut self) {
        self.salt.zeroize();
    }
}

fn random<const N: usize>() -> Result<[u8; N], VaultError> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes)
        .map_err(|e| VaultError::Crypto(format!("no secure randomness from the system: {e}")))?;
    Ok(bytes)
}

/// Turn the master password into the 32-byte key with Argon2id.
fn derive_key(
    password: &[u8],
    salt: &[u8; SALT_LEN],
    params: KdfParams,
) -> Result<Zeroizing<[u8; KEY_LEN]>, VaultError> {
    let crypto = |e: argon2::Error| VaultError::Crypto(format!("Argon2: {e}"));
    let argon = Argon2::new(
        Algorithm::Argon2id,
        Version::V0x13,
        Params::new(
            params.memory_kib,
            params.passes,
            params.lanes,
            Some(KEY_LEN),
        )
        .map_err(crypto)?,
    );
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    argon
        .hash_password_into(password, salt, key.as_mut())
        .map_err(crypto)?;
    Ok(key)
}

fn header(params: KdfParams, salt: &[u8; SALT_LEN], nonce: &[u8; NONCE_LEN]) -> Vec<u8> {
    let mut h = Vec::with_capacity(HEADER_LEN);
    h.extend_from_slice(MAGIC);
    h.push(FORMAT_VERSION);
    h.push(KDF_ARGON2ID);
    h.extend_from_slice(&params.memory_kib.to_le_bytes());
    h.extend_from_slice(&params.passes.to_le_bytes());
    h.extend_from_slice(&params.lanes.to_le_bytes());
    h.extend_from_slice(salt);
    h.extend_from_slice(nonce);
    debug_assert_eq!(h.len(), HEADER_LEN);
    h
}

struct ParsedHeader<'a> {
    params: KdfParams,
    salt: [u8; SALT_LEN],
    nonce: [u8; NONCE_LEN],
    header: &'a [u8],
    sealed: &'a [u8],
}

fn parse(file: &[u8]) -> Result<ParsedHeader<'_>, VaultError> {
    if file.len() < HEADER_LEN + TAG_LEN || &file[..8] != MAGIC {
        return Err(VaultError::Damaged);
    }
    if file[8] > FORMAT_VERSION {
        return Err(VaultError::TooNew);
    }
    if file[8] != FORMAT_VERSION || file[9] != KDF_ARGON2ID {
        return Err(VaultError::Damaged);
    }
    let u32_at = |i: usize| u32::from_le_bytes([file[i], file[i + 1], file[i + 2], file[i + 3]]);
    let params = KdfParams {
        memory_kib: u32_at(10),
        passes: u32_at(14),
        lanes: u32_at(18),
    };
    params.check()?;
    let mut salt = [0u8; SALT_LEN];
    salt.copy_from_slice(&file[22..22 + SALT_LEN]);
    let mut nonce = [0u8; NONCE_LEN];
    nonce.copy_from_slice(&file[22 + SALT_LEN..HEADER_LEN]);
    Ok(ParsedHeader {
        params,
        salt,
        nonce,
        header: &file[..HEADER_LEN],
        sealed: &file[HEADER_LEN..],
    })
}

impl Vault {
    /// A new, empty vault for `path`, locked with `master`. Not written until [`Vault::save`].
    pub fn create(path: PathBuf, master: &str, params: KdfParams) -> Result<Self, VaultError> {
        params.check()?;
        let salt = random::<SALT_LEN>()?;
        let key = derive_key(master.as_bytes(), &salt, params)?;
        Ok(Self {
            path,
            key,
            salt,
            params,
            entries: Vec::new(),
            settings: Settings::default(),
            next_id: 1,
        })
    }

    /// Unlock the vault file at `path` with `master`. Slow on purpose (Argon2id).
    pub fn open(path: PathBuf, master: &str) -> Result<Self, VaultError> {
        let file = std::fs::read(&path)
            .map_err(|e| VaultError::Io(format!("cannot read {}: {e}", path.display())))?;
        Self::open_bytes(path, &file, master)
    }

    fn open_bytes(path: PathBuf, file: &[u8], master: &str) -> Result<Self, VaultError> {
        let parsed = parse(file)?;
        let key = derive_key(master.as_bytes(), &parsed.salt, parsed.params)?;
        let plain = decrypt(&key, &parsed)?;
        let mut contents: Contents =
            serde_json::from_slice(&plain).map_err(|_| VaultError::Damaged)?;
        let next_id = contents
            .entries
            .iter()
            .map(|e| e.id + 1)
            .max()
            .unwrap_or(1)
            .max(contents.next_id);
        Ok(Self {
            path,
            key,
            salt: parsed.salt,
            params: parsed.params,
            entries: std::mem::take(&mut contents.entries),
            settings: contents.settings,
            next_id,
        })
    }

    /// Check `master` against this vault's key, for changing the master password.
    pub fn is_master(&self, master: &str) -> Result<bool, VaultError> {
        let key = derive_key(master.as_bytes(), &self.salt, self.params)?;
        // Constant-time comparison: look at every byte whatever the first difference.
        let diff = key
            .iter()
            .zip(self.key.iter())
            .fold(0u8, |acc, (a, b)| acc | (a ^ b));
        Ok(diff == 0)
    }

    /// Lock the vault with a new master password (and a new salt). Call [`Vault::save`]
    /// afterwards.
    pub fn change_master(&mut self, new_master: &str) -> Result<(), VaultError> {
        let salt = random::<SALT_LEN>()?;
        let key = derive_key(new_master.as_bytes(), &salt, KdfParams::DEFAULT)?;
        self.salt = salt;
        self.key = key;
        self.params = KdfParams::DEFAULT;
        Ok(())
    }

    /// The vault encrypted, exactly as it is written to disk.
    pub fn seal(&self) -> Result<Vec<u8>, VaultError> {
        // Write the JSON into one buffer big enough from the start, so it is not copied
        // into a bigger one (which would leave pieces of the old one in freed memory).
        let estimate = 4096
            + self
                .entries
                .iter()
                .map(|e| {
                    2 * (e.site.len() + e.username.len() + e.password.len() + e.notes.len()) + 128
                })
                .sum::<usize>();
        let mut plain = Zeroizing::new(Vec::with_capacity(estimate));
        // Serialise with the real entries borrowed, not cloned.
        #[derive(Serialize)]
        struct View<'a> {
            entries: &'a [Entry],
            settings: Settings,
            next_id: u64,
        }
        serde_json::to_writer(
            &mut *plain,
            &View {
                entries: &self.entries,
                settings: self.settings,
                next_id: self.next_id,
            },
        )
        .map_err(|e| VaultError::Crypto(format!("cannot write the vault: {e}")))?;
        let nonce = random::<NONCE_LEN>()?;
        let header = header(self.params, &self.salt, &nonce);
        let cipher = XChaCha20Poly1305::new_from_slice(self.key.as_ref())
            .map_err(|e| VaultError::Crypto(format!("cipher: {e}")))?;
        let sealed = cipher
            .encrypt(
                &XNonce::from(nonce),
                Payload {
                    msg: &plain,
                    aad: &header,
                },
            )
            .map_err(|_| VaultError::Crypto("encryption failed".to_owned()))?;
        let mut file = header;
        file.extend_from_slice(&sealed);
        Ok(file)
    }

    /// Encrypt and write the vault. The previous file is kept as `passwords.vault.bak`.
    pub fn save(&self) -> Result<(), VaultError> {
        let file = self.seal()?;
        write_file(&self.path, &file)
    }

    /// Add a login and return its id.
    pub fn add(&mut self, mut entry: Entry) -> u64 {
        let now = crate::store::now();
        entry.id = self.next_id;
        self.next_id += 1;
        entry.created = now;
        entry.updated = now;
        let id = entry.id;
        self.entries.push(entry);
        id
    }

    /// Replace the login with the same id. Returns false if there is none.
    pub fn update(&mut self, mut entry: Entry) -> bool {
        let Some(old) = self.entries.iter_mut().find(|e| e.id == entry.id) else {
            return false;
        };
        entry.created = old.created;
        entry.updated = crate::store::now();
        *old = entry;
        true
    }

    pub fn remove(&mut self, id: u64) {
        self.entries.retain(|e| e.id != id);
    }

    pub fn get(&self, id: u64) -> Option<&Entry> {
        self.entries.iter().find(|e| e.id == id)
    }

    /// Logins whose site, username or notes contain `query` (ignoring case), sorted by site.
    pub fn search(&self, query: &str) -> Vec<&Entry> {
        let query = query.trim().to_lowercase();
        let mut found: Vec<&Entry> = self
            .entries
            .iter()
            .filter(|e| {
                query.is_empty()
                    || e.site.to_lowercase().contains(&query)
                    || e.username.to_lowercase().contains(&query)
                    || e.notes.to_lowercase().contains(&query)
            })
            .collect();
        found.sort_by(|a, b| {
            a.site
                .to_lowercase()
                .cmp(&b.site.to_lowercase())
                .then_with(|| a.username.cmp(&b.username))
        });
        found
    }

    /// Logins for exactly this origin (see [`crate::passwords::autofill::origin_of`]).
    pub fn for_origin(&self, origin: &str) -> Vec<&Entry> {
        self.entries.iter().filter(|e| e.site == origin).collect()
    }

    /// True if a login with this site, username and password is already saved.
    pub fn contains(&self, site: &str, username: &str, password: &str) -> bool {
        self.entries
            .iter()
            .any(|e| e.site == site && e.username == username && e.password == password)
    }
}

fn decrypt(
    key: &[u8; KEY_LEN],
    parsed: &ParsedHeader<'_>,
) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    let cipher = XChaCha20Poly1305::new_from_slice(key)
        .map_err(|e| VaultError::Crypto(format!("cipher: {e}")))?;
    cipher
        .decrypt(
            &XNonce::from(parsed.nonce),
            Payload {
                msg: parsed.sealed,
                aad: parsed.header,
            },
        )
        .map(Zeroizing::new)
        .map_err(|_| VaultError::WrongPasswordOrDamaged)
}

/// Write through a temporary file so a crash never leaves half a vault, keeping the
/// previous vault as a `.bak` copy.
fn write_file(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let fail = |e: std::io::Error| VaultError::Io(format!("cannot save {}: {e}", path.display()));
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    if path.exists() {
        let _ = std::fs::copy(path, path.with_extension("vault.bak"));
    }
    let temp = path.with_extension("vault.saving");
    std::fs::write(&temp, bytes).map_err(fail)?;
    if std::fs::rename(&temp, path).is_err() {
        // Windows can refuse the move while another program (a virus scanner, a sync
        // client) has the file open. Write it in place instead.
        std::fs::write(path, bytes).map_err(fail)?;
        let _ = std::fs::remove_file(&temp);
    }
    Ok(())
}

/// Write an encrypted copy of the vault file next to it, named with the time, and return
/// its path. The copy opens with the same master password.
pub fn backup(path: &Path) -> Result<PathBuf, VaultError> {
    let target = path.with_file_name(format!("passwords-backup-{}.vault", crate::store::now()));
    std::fs::copy(path, &target)
        .map_err(|e| VaultError::Io(format!("cannot copy the vault: {e}")))?;
    Ok(target)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The lowest settings allowed, so the tests run quickly.
    const FAST: KdfParams = KdfParams::MIN;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "custom-browser-vault-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn sample(path: PathBuf) -> Vault {
        let mut vault = Vault::create(path, "correct horse battery staple", FAST).unwrap();
        vault.add(Entry::new(
            "https://example.com".into(),
            "mason".into(),
            "pa$$wörd \"quoted\"".into(),
            "line one\nline two".into(),
        ));
        vault.settings.auto_lock_minutes = 12;
        vault
    }

    #[test]
    fn round_trip_through_a_file() {
        let dir = temp_dir("round-trip");
        let path = dir.join(FILE_NAME);
        let vault = sample(path.clone());
        vault.save().unwrap();
        let opened = Vault::open(path.clone(), "correct horse battery staple").unwrap();
        assert_eq!(opened.entries, vault.entries);
        assert_eq!(opened.settings.auto_lock_minutes, 12);
        // The file must not contain anything readable.
        let raw = std::fs::read(&path).unwrap();
        for secret in [&b"mason"[..], b"example.com", b"line one"] {
            assert!(!raw.windows(secret.len()).any(|w| w == secret));
        }
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn every_save_uses_a_new_nonce() {
        let vault = sample(PathBuf::from("unused"));
        let a = vault.seal().unwrap();
        let b = vault.seal().unwrap();
        assert_ne!(a, b);
        assert_eq!(a[..HEADER_LEN - NONCE_LEN], b[..HEADER_LEN - NONCE_LEN]);
    }

    #[test]
    fn wrong_password_is_refused() {
        let vault = sample(PathBuf::from("unused"));
        let file = vault.seal().unwrap();
        let err = Vault::open_bytes("unused".into(), &file, "Correct horse battery staple")
            .err()
            .unwrap();
        assert_eq!(err, VaultError::WrongPasswordOrDamaged);
        assert!(Vault::open_bytes("unused".into(), &file, "").is_err());
    }

    #[test]
    fn any_changed_byte_is_detected() {
        let vault = sample(PathBuf::from("unused"));
        let file = vault.seal().unwrap();
        // One flipped bit in the ciphertext, the tag, the nonce or the salt.
        for index in [file.len() - 1, HEADER_LEN + 3, HEADER_LEN - 1, 22] {
            let mut bad = file.clone();
            bad[index] ^= 0x01;
            let err = Vault::open_bytes("unused".into(), &bad, "correct horse battery staple")
                .err()
                .unwrap();
            assert_eq!(err, VaultError::WrongPasswordOrDamaged, "byte {index}");
        }
        // Changing the Argon2 settings changes the key, so that fails too.
        let mut bad = file.clone();
        bad[14] += 1;
        assert!(Vault::open_bytes("unused".into(), &bad, "correct horse battery staple").is_err());
        // Cut short, wrong magic, newer format.
        assert_eq!(
            Vault::open_bytes("unused".into(), &file[..HEADER_LEN + 4], "x")
                .err()
                .unwrap(),
            VaultError::Damaged
        );
        let mut bad = file.clone();
        bad[0] = b'X';
        assert_eq!(
            Vault::open_bytes("unused".into(), &bad, "x").err().unwrap(),
            VaultError::Damaged
        );
        let mut bad = file;
        bad[8] = 9;
        assert_eq!(
            Vault::open_bytes("unused".into(), &bad, "x").err().unwrap(),
            VaultError::TooNew
        );
    }

    #[test]
    fn weak_or_huge_settings_in_a_file_are_refused() {
        let vault = sample(PathBuf::from("unused"));
        let mut file = vault.seal().unwrap();
        file[10..14].copy_from_slice(&64u32.to_le_bytes());
        assert_eq!(
            Vault::open_bytes("unused".into(), &file, "x")
                .err()
                .unwrap(),
            VaultError::Damaged
        );
        file[10..14].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(
            Vault::open_bytes("unused".into(), &file, "x")
                .err()
                .unwrap(),
            VaultError::Damaged
        );
    }

    #[test]
    fn changing_the_master_password() {
        let mut vault = sample(PathBuf::from("unused"));
        assert!(vault.is_master("correct horse battery staple").unwrap());
        assert!(!vault.is_master("something else").unwrap());
        vault.change_master("a brand new master password").unwrap();
        let file = vault.seal().unwrap();
        assert!(Vault::open_bytes("unused".into(), &file, "correct horse battery staple").is_err());
        let opened =
            Vault::open_bytes("unused".into(), &file, "a brand new master password").unwrap();
        assert_eq!(opened.entries.len(), 1);
    }

    #[test]
    fn add_update_remove_search() {
        let mut vault = sample(PathBuf::from("unused"));
        let id = vault.add(Entry::new(
            "https://github.com".into(),
            "octo".into(),
            "x".into(),
            String::new(),
        ));
        assert_eq!(vault.search("GIT").len(), 1);
        assert_eq!(vault.search("").len(), 2);
        assert_eq!(vault.for_origin("https://github.com").len(), 1);
        assert!(
            vault
                .for_origin("https://github.com.evil.example")
                .is_empty()
        );
        let mut changed = vault.get(id).unwrap().clone();
        changed.username = "octocat".into();
        assert!(vault.update(changed));
        assert_eq!(vault.get(id).unwrap().username, "octocat");
        vault.remove(id);
        assert!(vault.get(id).is_none());
        // Ids are never reused after a reopen.
        let file = vault.seal().unwrap();
        let mut opened =
            Vault::open_bytes("unused".into(), &file, "correct horse battery staple").unwrap();
        assert!(opened.add(Entry::default()) > id);
    }

    #[test]
    fn saving_keeps_a_backup_of_the_previous_file() {
        let dir = temp_dir("backup");
        let path = dir.join(FILE_NAME);
        let mut vault = sample(path.clone());
        vault.save().unwrap();
        vault.remove(1);
        vault.save().unwrap();
        let old = Vault::open(
            path.with_extension("vault.bak"),
            "correct horse battery staple",
        )
        .unwrap();
        assert_eq!(old.entries.len(), 1);
        let copy = backup(&path).unwrap();
        assert!(
            Vault::open(copy, "correct horse battery staple")
                .unwrap()
                .entries
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}

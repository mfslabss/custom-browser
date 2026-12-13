//! The password manager (see `docs/password-manager.md`).
//!
//! - [`vault`]: the encrypted file (Argon2id + XChaCha20-Poly1305) and the logins in it.
//! - [`generator`]: strong random passwords.
//! - [`import`]: CSV files from other password managers.
//! - [`autofill`]: filling and reading a page's login form, on a click only.
//! - [`panel`]: the Passwords panel.

pub mod autofill;
pub mod generator;
pub mod import;
pub mod panel;
pub mod vault;

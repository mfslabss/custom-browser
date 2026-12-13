//! Keeps note-app tokens (Notion, Joplin, Anytype, Capacities) in the operating system's
//! own password store, never in a plain file in the project folder:
//!
//! - **Windows:** Credential Manager (Control Panel > Credential Manager > Windows
//!   Credentials, entries named `custom-browser:notes-…`), through the Windows API.
//! - **macOS:** the login Keychain, through the built-in `security` command.
//! - **Linux:** the Secret Service keyring (GNOME Keyring, KWallet), through `secret-tool`
//!   (package `libsecret-tools`). Without it, the token goes into `data/notes-tokens.json`,
//!   readable only by your user, and the Notes panel says so.
//!
//! No new crates: Windows uses `windows-sys`, which the browser already has; macOS and
//! Linux use programs that come with the system.

fn account(target: &str) -> String {
    format!("notes-{target}")
}

/// Save the token for a target. Returns where it was saved.
pub fn save(target: &str, token: &str) -> Result<String, String> {
    let token = token.trim();
    if token.is_empty() {
        return Err("the token is empty".to_owned());
    }
    if token.len() > 2048 || token.chars().any(char::is_control) {
        return Err("that does not look like a token".to_owned());
    }
    os::save(&account(target), token)
}

/// The saved token for a target, if there is one.
pub fn load(target: &str) -> Option<String> {
    os::load(&account(target)).filter(|t| !t.is_empty())
}

/// Forget the token for a target.
pub fn delete(target: &str) -> Result<(), String> {
    os::delete(&account(target))
}

const SERVICE: &str = "custom-browser";

#[cfg(windows)]
#[allow(unsafe_code)]
mod os {
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };

    fn wide(text: &str) -> Vec<u16> {
        text.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn target_name(account: &str) -> Vec<u16> {
        wide(&format!("{}:{account}", super::SERVICE))
    }

    pub fn save(account: &str, token: &str) -> Result<String, String> {
        let mut name = target_name(account);
        let mut user = wide(account);
        let mut blob = token.as_bytes().to_vec();
        // SAFETY: an all-zero CREDENTIALW is valid (null pointers, zero sizes); every
        // pointer set below points into a buffer that lives until CredWriteW returns,
        // and CredWriteW only reads them.
        let ok = unsafe {
            let mut cred = std::mem::zeroed::<CREDENTIALW>();
            cred.Type = CRED_TYPE_GENERIC;
            cred.TargetName = name.as_mut_ptr();
            cred.UserName = user.as_mut_ptr();
            cred.CredentialBlobSize = blob.len() as u32;
            cred.CredentialBlob = blob.as_mut_ptr();
            cred.Persist = CRED_PERSIST_LOCAL_MACHINE;
            CredWriteW(&cred, 0)
        };
        if ok == 0 {
            return Err(format!(
                "Windows Credential Manager refused the token: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok("Windows Credential Manager".to_owned())
    }

    pub fn load(account: &str) -> Option<String> {
        let name = target_name(account);
        let mut cred: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: CredReadW writes a pointer to a buffer it allocated into `cred`; it is
        // read only when the call succeeded and freed with CredFree right after.
        unsafe {
            if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut cred) == 0 || cred.is_null() {
                return None;
            }
            let c = &*cred;
            let bytes = if c.CredentialBlob.is_null() {
                Vec::new()
            } else {
                std::slice::from_raw_parts(c.CredentialBlob, c.CredentialBlobSize as usize).to_vec()
            };
            CredFree(cred as *const _);
            String::from_utf8(bytes).ok()
        }
    }

    pub fn delete(account: &str) -> Result<(), String> {
        let name = target_name(account);
        // SAFETY: CredDeleteW only reads the name, which is a valid wide string.
        let ok = unsafe { CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if ok == 0 && load(account).is_some() {
            return Err(format!(
                "could not delete the token: {}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod os {
    use std::process::Command;

    use super::SERVICE;

    pub fn save(account: &str, token: &str) -> Result<String, String> {
        // `-U` replaces an older token. The token is passed as an argument, so it is
        // visible to other programs of your own user for the instant the command runs;
        // that is the usual tradeoff of the built-in `security` tool.
        let output = Command::new("/usr/bin/security")
            .args(["add-generic-password", "-U", "-s", SERVICE, "-a", account])
            .args(["-l", &format!("{SERVICE} {account}"), "-w", token])
            .output()
            .map_err(|e| format!("cannot run security: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "the Keychain refused the token: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ));
        }
        Ok("the macOS Keychain".to_owned())
    }

    pub fn load(account: &str) -> Option<String> {
        let output = Command::new("/usr/bin/security")
            .args(["find-generic-password", "-s", SERVICE, "-a", account, "-w"])
            .output()
            .ok()?;
        output
            .status
            .success()
            .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
    }

    pub fn delete(account: &str) -> Result<(), String> {
        let _ = Command::new("/usr/bin/security")
            .args(["delete-generic-password", "-s", SERVICE, "-a", account])
            .output();
        Ok(())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod os {
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::path::PathBuf;
    use std::process::{Command, Stdio};

    use super::SERVICE;

    fn secret_tool(args: &[&str], input: Option<&str>) -> Option<std::process::Output> {
        let mut child = Command::new("secret-tool")
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .ok()?;
        if let Some(mut stdin) = child.stdin.take() {
            // The token goes in through stdin, so it never shows up in a process list.
            let _ = stdin.write_all(input.unwrap_or_default().as_bytes());
        }
        child.wait_with_output().ok()
    }

    /// The fallback file when there is no keyring.
    fn file() -> PathBuf {
        crate::store::data_dir().join("notes-tokens.json")
    }

    fn read_file() -> BTreeMap<String, String> {
        std::fs::read(file())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn write_file(tokens: &BTreeMap<String, String>) -> Result<(), String> {
        use std::os::unix::fs::OpenOptionsExt;
        let path = file();
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let text = serde_json::to_string_pretty(tokens).map_err(|e| e.to_string())?;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&path)
            .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
        f.write_all(text.as_bytes()).map_err(|e| e.to_string())
    }

    pub fn save(account: &str, token: &str) -> Result<String, String> {
        let label = format!("--label={SERVICE} {account}");
        let args = ["store", &label, "service", SERVICE, "account", account];
        if secret_tool(&args, Some(token)).is_some_and(|o| o.status.success()) {
            return Ok("your keyring".to_owned());
        }
        let mut tokens = read_file();
        tokens.insert(account.to_owned(), token.to_owned());
        write_file(&tokens)?;
        Ok(format!(
            "{} (only your user can read it; install libsecret-tools to use your keyring)",
            file().display()
        ))
    }

    pub fn load(account: &str) -> Option<String> {
        let args = ["lookup", "service", SERVICE, "account", account];
        if let Some(out) = secret_tool(&args, None).filter(|o| o.status.success()) {
            let token = String::from_utf8_lossy(&out.stdout).trim().to_owned();
            if !token.is_empty() {
                return Some(token);
            }
        }
        read_file().remove(account)
    }

    pub fn delete(account: &str) -> Result<(), String> {
        let _ = secret_tool(&["clear", "service", SERVICE, "account", account], None);
        let mut tokens = read_file();
        if tokens.remove(account).is_some() {
            write_file(&tokens)?;
        }
        Ok(())
    }
}

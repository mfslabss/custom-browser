//! Mark finished downloads as coming from the internet, the way other browsers do, so the
//! operating system's own checks apply when they are opened: on Windows the "mark of the
//! web" (SmartScreen and Office's Protected View), on macOS the quarantine flag
//! (Gatekeeper), on Linux the address it came from. A file system that can't hold the
//! mark (a USB stick, for example) just doesn't get one.

use std::path::Path;

use url::Url;

/// Addresses with a password in them are never written down. (macOS's quarantine flag
/// holds no address, so it is unused there outside tests.)
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn clean(url: &Url) -> String {
    let mut url = url.clone();
    let _ = url.set_username("");
    let _ = url.set_password(None);
    if url.scheme() == "data" {
        return "data:".to_owned();
    }
    url.to_string()
}

#[cfg(windows)]
pub fn from_internet(path: &Path, url: &Url, referrer: Option<&Url>) {
    // An alternate data stream named Zone.Identifier; zone 3 is "Internet".
    let mut text = String::from("[ZoneTransfer]\r\nZoneId=3\r\n");
    if let Some(referrer) = referrer {
        text.push_str(&format!("ReferrerUrl={}\r\n", clean(referrer)));
    }
    text.push_str(&format!("HostUrl={}\r\n", clean(url)));
    let mut stream = path.as_os_str().to_os_string();
    stream.push(":Zone.Identifier");
    if let Err(err) = std::fs::write(&stream, text) {
        eprintln!(
            "downloads: could not mark {} as downloaded: {err}",
            path.display()
        );
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub fn from_internet(path: &Path, _url: &Url, _referrer: Option<&Url>) {
    use std::os::unix::ffi::OsStrExt;
    // flags;time (hex seconds);agent;id. 0081 = "downloaded, not yet opened".
    let value = format!("0081;{:x};custom-browser;", crate::store::now());
    let (Ok(c_path), Ok(name)) = (
        std::ffi::CString::new(path.as_os_str().as_bytes()),
        std::ffi::CString::new("com.apple.quarantine"),
    ) else {
        return;
    };
    // SAFETY: both strings are valid and NUL-terminated, and the value pointer and length
    // describe a live buffer.
    let result = unsafe {
        libc::setxattr(
            c_path.as_ptr(),
            name.as_ptr(),
            value.as_ptr().cast(),
            value.len(),
            0,
            0,
        )
    };
    if result != 0 {
        eprintln!("downloads: could not mark {} as downloaded", path.display());
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
#[allow(unsafe_code)]
pub fn from_internet(path: &Path, url: &Url, referrer: Option<&Url>) {
    use std::os::unix::ffi::OsStrExt;
    let Ok(c_path) = std::ffi::CString::new(path.as_os_str().as_bytes()) else {
        return;
    };
    let mut marks = vec![("user.xdg.origin.url", clean(url))];
    if let Some(referrer) = referrer {
        marks.push(("user.xdg.referrer.url", clean(referrer)));
    }
    for (name, value) in marks {
        let Ok(name) = std::ffi::CString::new(name) else {
            continue;
        };
        // SAFETY: both strings are valid and NUL-terminated, and the value pointer and
        // length describe a live buffer. Failure (no xattr support) is ignored.
        unsafe {
            libc::setxattr(
                c_path.as_ptr(),
                name.as_ptr(),
                value.as_ptr().cast(),
                value.len(),
                0,
            );
        }
    }
}

#[cfg(not(any(unix, windows)))]
pub fn from_internet(_path: &Path, _url: &Url, _referrer: Option<&Url>) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn passwords_are_left_out() {
        let url = Url::parse("https://me:secret@example.com/a.zip").unwrap();
        assert_eq!(clean(&url), "https://example.com/a.zip");
        let url = Url::parse("data:text/plain,hello").unwrap();
        assert_eq!(clean(&url), "data:");
    }
}

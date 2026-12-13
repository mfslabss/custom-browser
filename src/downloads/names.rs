//! File names for downloads: read from the server's `Content-Disposition` header or the
//! address, made safe for every operating system, and kept from overwriting files that
//! are already there.

use std::path::{Path, PathBuf};

use url::Url;

use super::kinds;

/// What a `Content-Disposition` header says.
#[derive(Debug, Default, PartialEq)]
pub struct Disposition {
    /// The server asked for the response to be saved rather than shown.
    pub attachment: bool,
    pub filename: Option<String>,
}

/// Read a `Content-Disposition` header (RFC 6266), given as raw bytes because some servers
/// send names in UTF-8 without encoding them.
pub fn parse_disposition(raw: &[u8]) -> Disposition {
    let text = String::from_utf8_lossy(raw);
    let mut parts = split_params(&text).into_iter();
    let kind = parts.next().unwrap_or_default();
    let mut plain = None;
    let mut extended = None;
    for part in parts {
        let Some((key, value)) = part.split_once('=') else {
            continue;
        };
        match key.trim().to_ascii_lowercase().as_str() {
            "filename" => plain = Some(unquote(value.trim())),
            "filename*" => extended = decode_ext_value(value.trim()),
            _ => {}
        }
    }
    // The encoded form wins (it is the one that can hold any name). A plain name that is
    // percent-encoded, which some servers send, is decoded too.
    let filename = extended.or_else(|| {
        plain.map(|name| {
            if name.contains('%') {
                percent_encoding::percent_decode_str(&name)
                    .decode_utf8()
                    .map(|s| s.into_owned())
                    .unwrap_or(name)
            } else {
                name
            }
        })
    });
    Disposition {
        attachment: kind.trim().eq_ignore_ascii_case("attachment"),
        filename: filename.filter(|f| !f.trim().is_empty()),
    }
}

/// Split at `;`, except inside quotes.
fn split_params(text: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut quoted = false;
    let mut escaped = false;
    for c in text.chars() {
        let current = parts.last_mut().expect("never empty");
        if escaped {
            current.push(c);
            escaped = false;
            continue;
        }
        match c {
            '\\' if quoted => {
                current.push(c);
                escaped = true;
            }
            '"' => {
                current.push(c);
                quoted = !quoted;
            }
            ';' if !quoted => parts.push(String::new()),
            _ => current.push(c),
        }
    }
    parts
}

/// `"a \"b\""` -> `a "b"`; a value without quotes is returned as it is.
fn unquote(value: &str) -> String {
    let Some(inner) = value.strip_prefix('"') else {
        return value.to_owned();
    };
    let inner = inner.strip_suffix('"').unwrap_or(inner);
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// `UTF-8''na%C3%AFve.txt` (RFC 8187) -> `naïve.txt`.
fn decode_ext_value(value: &str) -> Option<String> {
    let value = unquote(value);
    let mut pieces = value.splitn(3, '\'');
    let charset = pieces.next()?.to_ascii_lowercase();
    let _language = pieces.next()?;
    let encoded = pieces.next()?;
    let bytes: Vec<u8> = percent_encoding::percent_decode_str(encoded).collect();
    match charset.as_str() {
        "utf-8" => String::from_utf8(bytes).ok(),
        // ISO-8859-1 bytes are the first 256 Unicode characters.
        "iso-8859-1" | "latin1" => Some(bytes.iter().map(|&b| b as char).collect()),
        _ => None,
    }
}

/// The last part of an address's path, decoded, as a file name (empty if there is none).
pub fn name_from_url(url: &Url) -> String {
    if url.scheme() == "data" {
        return String::new();
    }
    let last = url
        .path_segments()
        .and_then(|mut s| s.next_back())
        .unwrap_or("");
    percent_encoding::percent_decode_str(last)
        .decode_utf8_lossy()
        .into_owned()
}

/// Windows refuses these names whatever the extension.
const RESERVED: &[&str] = &[
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Longest name kept, in bytes (most file systems allow 255).
const MAX_NAME: usize = 200;

/// Make a name safe to save on Windows, macOS and Linux: no folders, no characters that
/// are not allowed, no hidden direction marks that disguise the extension
/// (a right-to-left mark can make "photo[RLO]gpj.exe" show as "photoexe.jpg"), not a
/// reserved name, not too long.
pub fn sanitize(name: &str) -> String {
    // Only the last part, in case the name has a path in it.
    let name = name.rsplit(['/', '\\']).next().unwrap_or("");
    let mut clean: String = name
        .chars()
        .filter(|c| !is_bidi_control(*c))
        .map(|c| match c {
            '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    // Windows drops trailing dots and spaces; leading dots hide files elsewhere.
    clean = clean.trim().trim_end_matches(['.', ' ']).to_owned();
    if clean.starts_with('.') {
        clean.replace_range(..1, "_");
    }
    let stem = clean.split('.').next().unwrap_or("").trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(stem)) {
        clean.insert(0, '_');
    }
    if clean.len() > MAX_NAME {
        clean = shorten(&clean);
    }
    if clean.is_empty() || clean.chars().all(|c| c == '_') {
        clean = "download".to_owned();
    }
    clean
}

/// Characters that change text direction without being visible.
fn is_bidi_control(c: char) -> bool {
    matches!(
        c,
        '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{061c}'
    )
}

/// Cut a long name down, keeping its extension.
fn shorten(name: &str) -> String {
    let ext = kinds::extension(name)
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let keep = MAX_NAME.saturating_sub(ext.len());
    let stem = &name[..name.len() - ext.len()];
    let mut end = keep.min(stem.len());
    while !stem.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}{ext}", &stem[..end])
}

/// Choose the name to save under: the server's name, else the name the page gave the
/// link, else the end of the address, else "download". A name without an extension gets
/// one from the MIME type when that is known.
pub fn choose(
    disposition: Option<&str>,
    suggested: Option<&str>,
    url: &Url,
    mime: Option<&str>,
) -> String {
    let from_url = name_from_url(url);
    let raw = [disposition, suggested, Some(from_url.as_str())]
        .into_iter()
        .flatten()
        .find(|n| !n.trim().is_empty())
        .unwrap_or("download");
    let mut name = sanitize(raw);
    if kinds::extension(&name).is_none()
        && let Some(ext) = mime.and_then(kinds::ext_for_mime)
    {
        name = format!("{name}.{ext}");
    }
    name
}

/// The name split into the part before the extension and the extension (with its dot),
/// counting `.tar.gz`-style double extensions as one.
fn split_ext(name: &str) -> (&str, &str) {
    let lower = name.to_ascii_lowercase();
    for double in [".tar.gz", ".tar.bz2", ".tar.xz", ".tar.zst"] {
        if lower.ends_with(double) && name.len() > double.len() {
            let at = name.len() - double.len();
            return (&name[..at], &name[at..]);
        }
    }
    match kinds::extension(name) {
        Some(ext) => {
            let at = name.len() - ext.len() - 1;
            (&name[..at], &name[at..])
        }
        None => (name, ""),
    }
}

/// A path in `folder` for `name` that is not taken yet (neither the file nor its
/// unfinished `.part` file, nor any path in `also_taken`): `name`, then `name (1)`,
/// `name (2)`...
pub fn unique_path(folder: &Path, name: &str, also_taken: &[PathBuf]) -> PathBuf {
    let (stem, ext) = split_ext(name);
    for n in 0..10_000 {
        let candidate = if n == 0 {
            name.to_owned()
        } else {
            format!("{stem} ({n}){ext}")
        };
        let path = folder.join(&candidate);
        let taken = path.exists() || part_path(&path).exists() || also_taken.contains(&path);
        if !taken {
            return path;
        }
    }
    folder.join(format!("{stem} ({}){ext}", crate::store::now()))
}

/// Where a download is written until it is complete.
pub fn part_path(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    path.with_file_name(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dispositions() {
        let d = parse_disposition(b"attachment; filename=\"report 2024.pdf\"");
        assert!(d.attachment);
        assert_eq!(d.filename.as_deref(), Some("report 2024.pdf"));

        let d = parse_disposition(
            b"attachment; filename=\"fallback.txt\"; filename*=UTF-8''na%C3%AFve%20file.txt",
        );
        assert_eq!(d.filename.as_deref(), Some("naïve file.txt"));

        let d = parse_disposition(b"inline; filename=plain.png");
        assert!(!d.attachment);
        assert_eq!(d.filename.as_deref(), Some("plain.png"));

        let d = parse_disposition(b"ATTACHMENT; filename=\"semi;colon \\\"q\\\".zip\"");
        assert!(d.attachment);
        assert_eq!(d.filename.as_deref(), Some("semi;colon \"q\".zip"));

        let d = parse_disposition("attachment; filename=\"日本語.txt\"".as_bytes());
        assert_eq!(d.filename.as_deref(), Some("日本語.txt"));

        let d = parse_disposition(b"attachment; filename*=iso-8859-1'en'%E9t%E9.txt");
        assert_eq!(d.filename.as_deref(), Some("été.txt"));

        let d = parse_disposition(b"attachment; filename=\"my%20file.zip\"");
        assert_eq!(d.filename.as_deref(), Some("my file.zip"));

        assert_eq!(
            parse_disposition(b"attachment"),
            Disposition {
                attachment: true,
                filename: None
            }
        );
    }

    #[test]
    fn sanitizing() {
        assert_eq!(sanitize("../../etc/passwd"), "passwd");
        assert_eq!(sanitize("C:\\Windows\\evil.exe"), "evil.exe");
        assert_eq!(sanitize("a<b>c:d\"e|f?g*h.txt"), "a_b_c_d_e_f_g_h.txt");
        assert_eq!(sanitize("CON.txt"), "_CON.txt");
        assert_eq!(sanitize("lpt1"), "_lpt1");
        assert_eq!(sanitize("name. . "), "name");
        assert_eq!(sanitize(".htaccess"), "_htaccess");
        assert_eq!(sanitize("photo\u{202e}gpj.exe"), "photogpj.exe");
        assert_eq!(sanitize(""), "download");
        assert_eq!(sanitize("..."), "download");
        let long = format!("{}.zip", "x".repeat(400));
        let short = sanitize(&long);
        assert!(short.len() <= MAX_NAME && short.ends_with(".zip"));
        let long = format!("{}.zip", "é".repeat(300));
        assert!(sanitize(&long).ends_with(".zip"));
    }

    #[test]
    fn choosing() {
        let url = Url::parse("https://example.com/files/My%20Song.mp3?x=1").unwrap();
        assert_eq!(choose(None, None, &url, None), "My Song.mp3");
        assert_eq!(choose(Some("a.flac"), Some("b.mp3"), &url, None), "a.flac");
        assert_eq!(choose(None, Some("b.mp3"), &url, None), "b.mp3");
        let url = Url::parse("https://example.com/download?id=7").unwrap();
        assert_eq!(
            choose(None, None, &url, Some("application/zip")),
            "download.zip"
        );
        let url = Url::parse("https://example.com/").unwrap();
        assert_eq!(choose(None, None, &url, Some("image/png")), "download.png");
        assert_eq!(choose(None, None, &url, None), "download");
        let url = Url::parse("data:text/plain,hi").unwrap();
        assert_eq!(choose(None, None, &url, Some("text/plain")), "download.txt");
    }

    #[test]
    fn unique_paths() {
        let dir = crate::store::tests::temp_dir("names");
        assert_eq!(unique_path(&dir, "a.tar.gz", &[]), dir.join("a.tar.gz"));
        std::fs::write(dir.join("a.tar.gz"), b"").unwrap();
        assert_eq!(unique_path(&dir, "a.tar.gz", &[]), dir.join("a (1).tar.gz"));
        std::fs::write(dir.join("b.zip.part"), b"").unwrap();
        assert_eq!(unique_path(&dir, "b.zip", &[]), dir.join("b (1).zip"));
        let taken = [dir.join("c")];
        assert_eq!(unique_path(&dir, "c", &taken), dir.join("c (1)"));
    }
}

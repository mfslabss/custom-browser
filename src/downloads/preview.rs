//! Previews for the Downloads panel, made on a short-lived thread from the saved file
//! (never from the network, and never by running anything).
//!
//! - Pictures the browser can decode are shown, scaled down.
//! - Text, code, JSON (tidied), Markdown, CSV and similar are shown as text.
//! - ZIP-based files (ZIP, Word, Excel, PowerPoint, OpenDocument, EPUB, APK...) list their
//!   contents, and documents show their text.
//! - PDFs show their page count and title; MP4/MOV/M4A show their length and size;
//!   HEIC/AVIF pictures show their size; WAV and FLAC show their length.
//! - Anything else gets a card with its details.
//!
//! Only the start of a file is read where that is enough, and every preview has a size
//! cap, so a huge file can't slow the browser down or fill its memory.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use super::kinds::{self, Look};

/// Longest text shown.
const TEXT_LIMIT: usize = 256 * 1024;
/// Largest picture file decoded, and the most memory decoding may use.
const IMAGE_FILE_LIMIT: u64 = 80 * 1024 * 1024;
const IMAGE_MEMORY_LIMIT: u64 = 512 * 1024 * 1024;
/// Pictures are shown at most this many pixels across.
const IMAGE_SIDE: u32 = 1200;
/// Most ZIP entries listed.
const ZIP_LIST_LIMIT: usize = 400;

/// A finished preview.
pub struct Preview {
    /// Details such as the size of a picture or the length of a video, as label and value.
    pub facts: Vec<(String, String)>,
    pub body: Body,
}

pub enum Body {
    Image(egui::ColorImage),
    Text {
        text: String,
        cut: bool,
    },
    Zip {
        entries: Vec<(String, u64)>,
        more: usize,
        text: Option<String>,
    },
    /// Nothing to show beyond the facts; the text says why.
    None(String),
}

/// Make the preview for a saved file.
pub fn build(path: &Path, mime: Option<&str>) -> Preview {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    let head = read_head(path, 64 * 1024).unwrap_or_default();
    let kind = kinds::by_name(&name)
        .or_else(|| mime.and_then(kinds::by_mime))
        .or_else(|| kinds::sniff(&head));
    let mut facts = Vec::new();
    if kinds::looks_like_program(&head) && kind.is_none_or(|k| !k.risky) {
        facts.push((
            "Warning".to_owned(),
            "This file is a program even though its name doesn't say so".to_owned(),
        ));
    }
    let look = match kind {
        Some(kind) => kind.look,
        None if looks_like_text(&head) => Look::Text,
        None => Look::Card,
    };
    let body = match look {
        Look::Image => image(path, &mut facts),
        Look::Text => text(path, &name, &head),
        Look::Zip => zip(path, &name, &mut facts),
        Look::Pdf => {
            pdf(path, &head, &mut facts);
            Body::None("PDF pages can't be drawn here. Open it to read it.".to_owned())
        }
        Look::Media => {
            media(path, &mut facts);
            Body::None(match kind.map(|k| k.group) {
                Some(kinds::Group::Image) => {
                    "This picture format can't be drawn here. Open it to see it.".to_owned()
                }
                _ => "Audio and video can't be played here. Open it to play it.".to_owned(),
            })
        }
        Look::Card => {
            if head.starts_with(b"RIFF") && head.get(8..12) == Some(b"WAVE") {
                wav(&head, &mut facts);
            } else if head.starts_with(b"fLaC") {
                flac(&head, &mut facts);
            }
            Body::None("No preview for this kind of file.".to_owned())
        }
    };
    Preview { facts, body }
}

fn read_head(path: &Path, limit: usize) -> std::io::Result<Vec<u8>> {
    let mut buffer = Vec::with_capacity(limit.min(1 << 20));
    std::fs::File::open(path)?
        .take(limit as u64)
        .read_to_end(&mut buffer)?;
    Ok(buffer)
}

/// UTF-8 (or plain ASCII) without zero bytes.
fn looks_like_text(head: &[u8]) -> bool {
    if head.is_empty() || head.contains(&0) {
        return false;
    }
    match std::str::from_utf8(head) {
        Ok(_) => true,
        // Cut in the middle of a character at the end of the sample.
        Err(e) => e.error_len().is_none(),
    }
}

fn image(path: &Path, facts: &mut Vec<(String, String)>) -> Body {
    let size = std::fs::metadata(path).map(|m| m.len()).unwrap_or(0);
    if size > IMAGE_FILE_LIMIT {
        return Body::None("This picture is too large to preview.".to_owned());
    }
    let decoded = (|| -> Result<image::DynamicImage, String> {
        let mut reader = image::ImageReader::open(path)
            .map_err(|e| e.to_string())?
            .with_guessed_format()
            .map_err(|e| e.to_string())?;
        let mut limits = image::Limits::default();
        limits.max_alloc = Some(IMAGE_MEMORY_LIMIT);
        reader.limits(limits);
        reader.decode().map_err(|e| e.to_string())
    })();
    match decoded {
        Ok(picture) => {
            facts.push((
                "Dimensions".to_owned(),
                format!("{} × {} pixels", picture.width(), picture.height()),
            ));
            let picture = if picture.width() > IMAGE_SIDE || picture.height() > IMAGE_SIDE {
                picture.thumbnail(IMAGE_SIDE, IMAGE_SIDE)
            } else {
                picture
            };
            let rgba = picture.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            Body::Image(egui::ColorImage::from_rgba_unmultiplied(
                size,
                rgba.as_raw(),
            ))
        }
        Err(err) => Body::None(format!("This picture can't be shown: {err}")),
    }
}

fn text(path: &Path, name: &str, head: &[u8]) -> Body {
    let Ok(bytes) = read_head(path, TEXT_LIMIT + 1) else {
        return Body::None("The file can't be read.".to_owned());
    };
    if !looks_like_text(&head[..head.len().min(8192)]) && head.contains(&0) {
        return Body::None("This file is not plain text.".to_owned());
    }
    let cut = bytes.len() > TEXT_LIMIT;
    let bytes = &bytes[..bytes.len().min(TEXT_LIMIT)];
    let mut text = String::from_utf8_lossy(bytes).into_owned();
    // Tidy JSON that arrived on one line, when the whole file is here.
    let ext = kinds::extension(name).unwrap_or_default();
    if !cut
        && matches!(ext.as_str(), "json" | "geojson" | "ipynb" | "gltf")
        && let Ok(value) = serde_json::from_str::<serde_json::Value>(&text)
        && let Ok(pretty) = serde_json::to_string_pretty(&value)
    {
        text = pretty;
    }
    Body::Text { text, cut }
}

// ---- ZIP ----

/// One file inside a ZIP.
struct ZipEntry {
    name: String,
    method: u16,
    compressed: u64,
    size: u64,
    /// Where its local header starts (already corrected for data before the ZIP).
    offset: u64,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

/// Read a ZIP's table of contents (its central directory, at the end of the file).
fn zip_entries(file: &mut std::fs::File) -> Option<Vec<ZipEntry>> {
    let len = file.metadata().ok()?.len();
    let tail_len = len.min(66_000 + 22);
    file.seek(SeekFrom::Start(len - tail_len)).ok()?;
    let mut tail = vec![0; tail_len as usize];
    file.read_exact(&mut tail).ok()?;
    let eocd = (0..tail.len().saturating_sub(21))
        .rev()
        .find(|&i| tail[i..].starts_with(b"PK\x05\x06"))?;
    let mut count = u64::from(u16_at(&tail, eocd + 10)?);
    let mut cd_size = u64::from(u32_at(&tail, eocd + 12)?);
    let mut cd_offset = u64::from(u32_at(&tail, eocd + 16)?);
    let eocd_pos = len - tail_len + eocd as u64;
    let mut cd_end = eocd_pos;
    // ZIP64: the real numbers are in another record just before.
    if cd_offset == u64::from(u32::MAX) || count == u64::from(u16::MAX) {
        let locator = eocd.checked_sub(20)?;
        if tail[locator..].starts_with(b"PK\x06\x07") {
            let record_pos = u64_at(&tail, locator + 8)?;
            file.seek(SeekFrom::Start(record_pos)).ok()?;
            let mut record = [0u8; 56];
            file.read_exact(&mut record).ok()?;
            if record.starts_with(b"PK\x06\x06") {
                count = u64_at(&record, 32)?;
                cd_size = u64_at(&record, 40)?;
                cd_offset = u64_at(&record, 48)?;
                cd_end = record_pos;
            }
        }
    }
    // Data before the ZIP (a self-extracting program, a browser extension header) shifts
    // every offset.
    let cd_start = cd_end.checked_sub(cd_size)?;
    let shift = cd_start.saturating_sub(cd_offset);
    if cd_size > 64 * 1024 * 1024 {
        return None;
    }
    file.seek(SeekFrom::Start(cd_start)).ok()?;
    let mut cd = vec![0; cd_size as usize];
    file.read_exact(&mut cd).ok()?;
    let mut entries = Vec::new();
    let mut at = 0;
    while entries.len() < count.min(100_000) as usize && cd[at..].starts_with(b"PK\x01\x02") {
        let method = u16_at(&cd, at + 10)?;
        let mut compressed = u64::from(u32_at(&cd, at + 20)?);
        let mut size = u64::from(u32_at(&cd, at + 24)?);
        let name_len = usize::from(u16_at(&cd, at + 28)?);
        let extra_len = usize::from(u16_at(&cd, at + 30)?);
        let comment_len = usize::from(u16_at(&cd, at + 32)?);
        let mut offset = u64::from(u32_at(&cd, at + 42)?);
        let name = String::from_utf8_lossy(cd.get(at + 46..at + 46 + name_len)?).into_owned();
        // ZIP64 sizes live in an extra field.
        let extra = cd.get(at + 46 + name_len..at + 46 + name_len + extra_len)?;
        let mut e = 0;
        while e + 4 <= extra.len() {
            let tag = u16_at(extra, e)?;
            let field_len = usize::from(u16_at(extra, e + 2)?);
            if tag == 1 {
                let mut f = e + 4;
                for value in [&mut size, &mut compressed, &mut offset] {
                    if *value == u64::from(u32::MAX) {
                        *value = u64_at(extra, f)?;
                        f += 8;
                    }
                }
            }
            e += 4 + field_len;
        }
        entries.push(ZipEntry {
            name,
            method,
            compressed,
            size,
            offset: offset + shift,
        });
        at += 46 + name_len + extra_len + comment_len;
    }
    Some(entries)
}

/// Unpack one (small) file from a ZIP, at most `limit` bytes of it.
fn zip_read(file: &mut std::fs::File, entry: &ZipEntry, limit: u64) -> Option<Vec<u8>> {
    file.seek(SeekFrom::Start(entry.offset)).ok()?;
    let mut local = [0u8; 30];
    file.read_exact(&mut local).ok()?;
    if !local.starts_with(b"PK\x03\x04") {
        return None;
    }
    let skip = u64::from(u16_at(&local, 26)?) + u64::from(u16_at(&local, 28)?);
    file.seek(SeekFrom::Current(skip as i64)).ok()?;
    let raw = file.take(entry.compressed);
    let mut out = Vec::new();
    match entry.method {
        0 => raw.take(limit).read_to_end(&mut out).ok()?,
        8 => flate2::read::DeflateDecoder::new(raw)
            .take(limit)
            .read_to_end(&mut out)
            .ok()?,
        _ => return None,
    };
    Some(out)
}

fn zip(path: &Path, name: &str, facts: &mut Vec<(String, String)>) -> Body {
    let Ok(mut file) = std::fs::File::open(path) else {
        return Body::None("The file can't be read.".to_owned());
    };
    let Some(entries) = zip_entries(&mut file) else {
        return Body::None("The contents can't be read (the ZIP may be damaged).".to_owned());
    };
    let files = entries.iter().filter(|e| !e.name.ends_with('/')).count();
    let unpacked: u64 = entries.iter().map(|e| e.size).sum();
    facts.push((
        "Contents".to_owned(),
        format!("{files} files, {} unpacked", super::size_text(unpacked)),
    ));
    let text = document_text(
        &mut file,
        &entries,
        &kinds::extension(name).unwrap_or_default(),
    );
    let more = entries.len().saturating_sub(ZIP_LIST_LIMIT);
    let entries = entries
        .into_iter()
        .take(ZIP_LIST_LIMIT)
        .map(|e| (e.name, e.size))
        .collect();
    Body::Zip {
        entries,
        more,
        text,
    }
}

/// The text of an Office, OpenDocument or EPUB file.
fn document_text(file: &mut std::fs::File, entries: &[ZipEntry], ext: &str) -> Option<String> {
    // Which files hold the text, and which tag ends a paragraph.
    let (parts, paragraph): (Vec<&ZipEntry>, &str) = match ext {
        "docx" | "docm" => (named(entries, |n| n == "word/document.xml"), "</w:p>"),
        "pptx" | "pptm" => {
            let mut slides = named(entries, |n| {
                n.starts_with("ppt/slides/slide") && n.ends_with(".xml")
            });
            slides.sort_by_key(|e| number_in(&e.name));
            (slides, "</a:p>")
        }
        "xlsx" | "xlsm" => (named(entries, |n| n == "xl/sharedStrings.xml"), "</si>"),
        "odt" | "ods" | "odp" => (named(entries, |n| n == "content.xml"), "</text:p>"),
        "epub" => (
            named(entries, |n| {
                let n = n.to_ascii_lowercase();
                (n.ends_with(".xhtml") || n.ends_with(".html")) && !n.contains("nav")
            }),
            "</p>",
        ),
        _ => return None,
    };
    let mut text = String::new();
    for entry in parts {
        if entry.size > 32 * 1024 * 1024 {
            continue;
        }
        let xml = zip_read(file, entry, 8 * 1024 * 1024)?;
        let chunk = xml_text(&String::from_utf8_lossy(&xml), paragraph);
        if !chunk.trim().is_empty() {
            text.push_str(chunk.trim());
            text.push_str("\n\n");
        }
        if text.len() > TEXT_LIMIT {
            break;
        }
    }
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

fn named(entries: &[ZipEntry], pick: impl Fn(&str) -> bool) -> Vec<&ZipEntry> {
    entries.iter().filter(|e| pick(&e.name)).collect()
}

fn number_in(name: &str) -> u32 {
    name.chars()
        .filter(char::is_ascii_digit)
        .collect::<String>()
        .parse()
        .unwrap_or(0)
}

/// The words in an XML document, one paragraph per line.
fn xml_text(xml: &str, paragraph_end: &str) -> String {
    let mut out = String::new();
    let mut rest = xml;
    // Skip an HTML head (titles and styles are not body text).
    if let Some(body) = rest.find("<body") {
        rest = &rest[body..];
    }
    while let Some(open) = rest.find('<') {
        out.push_str(&unescape(&rest[..open]));
        let Some(close) = rest[open..].find('>') else {
            break;
        };
        let tag = &rest[open..open + close + 1];
        if tag == paragraph_end || tag.starts_with("<br") || tag.starts_with("<w:br") {
            out.push('\n');
        } else if tag.starts_with("<w:tab") || tag.starts_with("<text:tab") {
            out.push('\t');
        }
        rest = &rest[open + close + 1..];
        if out.len() > TEXT_LIMIT {
            break;
        }
    }
    out
}

fn unescape(text: &str) -> String {
    if !text.contains('&') {
        return text.to_owned();
    }
    let mut out = String::new();
    let mut rest = text;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let Some(semi) = rest[amp..].find(';').filter(|&s| s <= 10) else {
            out.push('&');
            rest = &rest[amp + 1..];
            continue;
        };
        let entity = &rest[amp + 1..amp + semi];
        let c = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            "nbsp" => Some('\u{a0}'),
            _ => entity
                .strip_prefix("#x")
                .and_then(|h| u32::from_str_radix(h, 16).ok())
                .or_else(|| entity.strip_prefix('#').and_then(|d| d.parse().ok()))
                .and_then(char::from_u32),
        };
        match c {
            Some(c) => out.push(c),
            None => out.push_str(&rest[amp..amp + semi + 1]),
        }
        rest = &rest[amp + semi + 1..];
    }
    out.push_str(rest);
    out
}

// ---- PDF ----

fn pdf(path: &Path, head: &[u8], facts: &mut Vec<(String, String)>) {
    if let Some(version) = head
        .strip_prefix(b"%PDF-")
        .and_then(|rest| rest.get(..3))
        .and_then(|v| std::str::from_utf8(v).ok())
    {
        facts.push(("Version".to_owned(), format!("PDF {version}")));
    }
    // Look through the first 64 MB for page objects, the page count and the title. PDFs
    // that pack these into compressed streams don't say, and are reported as such.
    let Ok(bytes) = read_head(path, 64 * 1024 * 1024) else {
        return;
    };
    let pages = count_pages(&bytes);
    let declared = find_all(&bytes, b"/Count ")
        .filter_map(|at| leading_number(&bytes[at + 7..]))
        .max();
    match declared.or((pages > 0).then_some(pages)) {
        Some(n) => facts.push(("Pages".to_owned(), n.to_string())),
        None => facts.push(("Pages".to_owned(), "not stated in plain text".to_owned())),
    }
    if let Some(title) = pdf_title(&bytes) {
        facts.push(("Title".to_owned(), title));
    }
    if find_all(&bytes, b"/Encrypt").next().is_some() {
        facts.push((
            "Protected".to_owned(),
            "yes (may need a password)".to_owned(),
        ));
    }
    if find_all(&bytes, b"/JavaScript").next().is_some() {
        facts.push((
            "Note".to_owned(),
            "contains scripts (PDF readers may ask before running them)".to_owned(),
        ));
    }
}

fn find_all<'a>(haystack: &'a [u8], needle: &'a [u8]) -> impl Iterator<Item = usize> + 'a {
    haystack
        .windows(needle.len())
        .enumerate()
        .filter(move |(_, w)| *w == needle)
        .map(|(i, _)| i)
}

fn leading_number(bytes: &[u8]) -> Option<usize> {
    let digits: Vec<u8> = bytes
        .iter()
        .copied()
        .skip_while(|b| *b == b' ')
        .take_while(u8::is_ascii_digit)
        .collect();
    std::str::from_utf8(&digits).ok()?.parse().ok()
}

/// `/Type /Page` and `/Type/Page`, but not `/Pages`.
fn count_pages(bytes: &[u8]) -> usize {
    let mut count = 0;
    for needle in [&b"/Type /Page"[..], b"/Type/Page"] {
        count += find_all(bytes, needle)
            .filter(|&at| bytes.get(at + needle.len()) != Some(&b's'))
            .count();
    }
    count
}

/// The `/Title (...)` of an uncompressed document information dictionary.
fn pdf_title(bytes: &[u8]) -> Option<String> {
    let at = find_all(bytes, b"/Title").next()?;
    let rest = &bytes[at + 6..];
    let rest = &rest[rest.iter().position(|b| *b != b' ')?..];
    let inner = rest.strip_prefix(b"(")?;
    let mut out = Vec::new();
    let mut depth = 0;
    let mut escaped = false;
    for &b in inner.iter().take(512) {
        if escaped {
            out.push(b);
            escaped = false;
            continue;
        }
        match b {
            b'\\' => escaped = true,
            b'(' => {
                depth += 1;
                out.push(b);
            }
            b')' if depth == 0 => break,
            b')' => {
                depth -= 1;
                out.push(b);
            }
            _ => out.push(b),
        }
    }
    // UTF-16 titles start with a byte order mark.
    let title = if out.starts_with(&[0xfe, 0xff]) {
        let units: Vec<u16> = out[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_be_bytes(*c))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        out.iter().map(|&b| b as char).collect()
    };
    let title = title.trim().to_owned();
    (!title.is_empty()).then_some(title)
}

// ---- MP4 / MOV / HEIC / AVIF ----

/// Boxes of an ISO media file (MP4 and relatives): (type, start of content, end).
fn boxes(data: &[u8]) -> Vec<([u8; 4], usize, usize)> {
    let mut out = Vec::new();
    let mut at = 0;
    while at + 8 <= data.len() {
        let size = u32_at_be(data, at).unwrap_or(0) as u64;
        let kind: [u8; 4] = data[at + 4..at + 8].try_into().unwrap_or_default();
        let (header, size) = match size {
            1 => (16, u64_at_be(data, at + 8).unwrap_or(0)),
            0 => (8, (data.len() - at) as u64),
            n => (8, n),
        };
        if size < header as u64 {
            break;
        }
        let end = (at as u64 + size).min(data.len() as u64) as usize;
        out.push((kind, at + header, end));
        at = end;
    }
    out
}

fn u32_at_be(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_be_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn u64_at_be(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_be_bytes(b.get(at..at + 8)?.try_into().ok()?))
}

fn media(path: &Path, facts: &mut Vec<(String, String)>) {
    let Ok(mut file) = std::fs::File::open(path) else {
        return;
    };
    let len = file.metadata().map(|m| m.len()).unwrap_or(0);
    // Walk the top-level boxes by their headers alone; only `moov` (the index) and `meta`
    // (picture details) are read, and only when they are reasonably small.
    let mut at = 0u64;
    while at + 8 <= len {
        let mut header = [0u8; 16];
        if file.seek(SeekFrom::Start(at)).is_err() || file.read_exact(&mut header[..8]).is_err() {
            break;
        }
        let mut size = u64::from(u32_at_be(&header, 0).unwrap_or(0));
        let kind: [u8; 4] = header[4..8].try_into().unwrap_or_default();
        let mut header_len = 8;
        if size == 1 {
            if file.read_exact(&mut header[8..16]).is_err() {
                break;
            }
            size = u64_at_be(&header, 8).unwrap_or(0);
            header_len = 16;
        } else if size == 0 {
            size = len - at;
        }
        if size < header_len {
            break;
        }
        if (&kind == b"moov" || &kind == b"meta") && size < 32 * 1024 * 1024 {
            let mut content = vec![0; (size - header_len) as usize];
            if file.read_exact(&mut content).is_ok() {
                if &kind == b"moov" {
                    movie_facts(&content, facts);
                } else {
                    picture_facts(&content, facts);
                }
            }
        }
        at += size;
    }
}

fn movie_facts(moov: &[u8], facts: &mut Vec<(String, String)>) {
    for (kind, start, end) in boxes(moov) {
        let content = &moov[start..end];
        match &kind {
            b"mvhd" => {
                let v1 = content.first() == Some(&1);
                let (scale, duration) = if v1 {
                    (u32_at_be(content, 20), u64_at_be(content, 24))
                } else {
                    (
                        u32_at_be(content, 12),
                        u32_at_be(content, 16).map(u64::from),
                    )
                };
                if let (Some(scale), Some(duration)) = (scale, duration)
                    && scale > 0
                {
                    facts.push(("Length".to_owned(), clock(duration / u64::from(scale))));
                }
            }
            b"trak" => {
                for (kind, start, end) in boxes(content) {
                    if &kind != b"tkhd" {
                        continue;
                    }
                    let tkhd = &content[start..end];
                    let at = if tkhd.first() == Some(&1) { 88 } else { 76 };
                    let (Some(w), Some(h)) = (u32_at_be(tkhd, at), u32_at_be(tkhd, at + 4)) else {
                        continue;
                    };
                    let (w, h) = (w >> 16, h >> 16);
                    if w > 0 && h > 0 && !facts.iter().any(|(l, _)| l == "Picture") {
                        facts.push(("Picture".to_owned(), format!("{w} × {h} pixels")));
                    }
                }
            }
            _ => {}
        }
    }
}

/// HEIC and AVIF keep each picture's size in an `ispe` box; the largest is the photo.
fn picture_facts(meta: &[u8], facts: &mut Vec<(String, String)>) {
    let largest = find_all(meta, b"ispe")
        .filter_map(|at| Some((u32_at_be(meta, at + 8)?, u32_at_be(meta, at + 12)?)))
        .max_by_key(|(w, h)| u64::from(*w) * u64::from(*h));
    if let Some((w, h)) = largest {
        facts.push(("Dimensions".to_owned(), format!("{w} × {h} pixels")));
    }
}

fn wav(head: &[u8], facts: &mut Vec<(String, String)>) {
    let mut at = 12;
    let mut byte_rate = None;
    while at + 8 <= head.len() {
        let id = &head[at..at + 4];
        let size = u32_at(head, at + 4).unwrap_or(0) as usize;
        if id == b"fmt " {
            byte_rate = u32_at(head, at + 16);
        } else if id == b"data"
            && let Some(rate) = byte_rate.filter(|r| *r > 0)
        {
            facts.push(("Length".to_owned(), clock(size as u64 / u64::from(rate))));
            return;
        }
        at += 8 + size + (size & 1);
    }
}

fn flac(head: &[u8], facts: &mut Vec<(String, String)>) {
    // STREAMINFO: sample rate (20 bits) and total samples (36 bits).
    let Some(info) = head.get(18..26) else { return };
    let rate = (u32::from(info[0]) << 12) | (u32::from(info[1]) << 4) | (u32::from(info[2]) >> 4);
    let samples = (u64::from(info[3] & 0x0f) << 32)
        | u64::from(u32::from_be_bytes([info[4], info[5], info[6], info[7]]));
    if rate > 0 && samples > 0 {
        facts.push(("Length".to_owned(), clock(samples / u64::from(rate))));
    }
}

/// 3725 -> "1:02:05".
fn clock(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    /// A ZIP file with stored (uncompressed) entries.
    pub fn make_zip(files: &[(&str, &[u8])]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut cd = Vec::new();
        for (name, data) in files {
            let offset = out.len() as u32;
            let crc = 0u32; // Not checked by the preview.
            let mut local = Vec::new();
            local.extend_from_slice(b"PK\x03\x04");
            local.extend_from_slice(&[20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            local.extend_from_slice(&crc.to_le_bytes());
            local.extend_from_slice(&(data.len() as u32).to_le_bytes());
            local.extend_from_slice(&(data.len() as u32).to_le_bytes());
            local.extend_from_slice(&(name.len() as u16).to_le_bytes());
            local.extend_from_slice(&0u16.to_le_bytes());
            local.extend_from_slice(name.as_bytes());
            local.extend_from_slice(data);
            out.extend_from_slice(&local);
            cd.extend_from_slice(b"PK\x01\x02");
            cd.extend_from_slice(&[20, 0, 20, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
            cd.extend_from_slice(&crc.to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(data.len() as u32).to_le_bytes());
            cd.extend_from_slice(&(name.len() as u16).to_le_bytes());
            cd.extend_from_slice(&[0; 12]);
            cd.extend_from_slice(&offset.to_le_bytes());
            cd.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&cd);
        out.extend_from_slice(b"PK\x05\x06");
        out.extend_from_slice(&[0, 0, 0, 0]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(cd.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes());
        out
    }

    fn write(dir: &Path, name: &str, data: &[u8]) -> std::path::PathBuf {
        let path = dir.join(name);
        std::fs::File::create(&path)
            .unwrap()
            .write_all(data)
            .unwrap();
        path
    }

    #[test]
    fn word_document_text() {
        let dir = crate::store::tests::temp_dir("preview-docx");
        let xml = b"<?xml version=\"1.0\"?><w:document><w:body><w:p><w:r><w:t>Hello &amp; welcome</w:t></w:r></w:p><w:p><w:r><w:t>Second</w:t></w:r></w:p></w:body></w:document>";
        let zip = make_zip(&[("[Content_Types].xml", b"<x/>"), ("word/document.xml", xml)]);
        // Something in front, as in a self-extracting file.
        let mut shifted = b"junk before the zip".to_vec();
        shifted.extend_from_slice(&zip);
        let path = write(&dir, "letter.docx", &shifted);
        let preview = build(&path, None);
        let Body::Zip { entries, text, .. } = preview.body else {
            panic!("not a zip preview");
        };
        assert_eq!(entries.len(), 2);
        assert_eq!(text.as_deref(), Some("Hello & welcome\nSecond"));
    }

    #[test]
    fn text_and_json() {
        let dir = crate::store::tests::temp_dir("preview-text");
        let path = write(&dir, "data.json", br#"{"a":[1,2]}"#);
        let Body::Text { text, cut } = build(&path, None).body else {
            panic!("not text");
        };
        assert!(!cut);
        assert!(text.contains("\n"), "{text}");
        let path = write(&dir, "README", b"just words\n");
        assert!(matches!(build(&path, None).body, Body::Text { .. }));
        let path = write(&dir, "blob", b"\0\x01\x02binary");
        assert!(matches!(build(&path, None).body, Body::None(_)));
    }

    #[test]
    fn pdf_facts() {
        let dir = crate::store::tests::temp_dir("preview-pdf");
        let pdf = b"%PDF-1.7\n1 0 obj <</Type /Pages /Kids [2 0 R 3 0 R] /Count 2>> endobj\n2 0 obj <</Type /Page>> endobj\n3 0 obj <</Type/Page>> endobj\n4 0 obj <</Title (My \\(great\\) report)>> endobj\n%%EOF";
        let path = write(&dir, "r.pdf", pdf);
        let facts = build(&path, None).facts;
        assert!(
            facts.contains(&("Pages".to_owned(), "2".to_owned())),
            "{facts:?}"
        );
        assert!(facts.contains(&("Title".to_owned(), "My (great) report".to_owned())));
        assert!(facts.contains(&("Version".to_owned(), "PDF 1.7".to_owned())));
    }

    #[test]
    fn mp4_length_and_size() {
        let dir = crate::store::tests::temp_dir("preview-mp4");
        let mut mvhd = vec![0u8; 100];
        mvhd[12..16].copy_from_slice(&1000u32.to_be_bytes());
        mvhd[16..20].copy_from_slice(&125_000u32.to_be_bytes());
        let mut tkhd = vec![0u8; 84];
        tkhd[76..80].copy_from_slice(&(1920u32 << 16).to_be_bytes());
        tkhd[80..84].copy_from_slice(&(1080u32 << 16).to_be_bytes());
        let boxed = |kind: &[u8], content: &[u8]| {
            let mut b = ((content.len() + 8) as u32).to_be_bytes().to_vec();
            b.extend_from_slice(kind);
            b.extend_from_slice(content);
            b
        };
        let trak = boxed(b"trak", &boxed(b"tkhd", &tkhd));
        let mut moov_content = boxed(b"mvhd", &mvhd);
        moov_content.extend_from_slice(&trak);
        let mut file = boxed(b"ftyp", b"isom\0\0\0\0");
        file.extend_from_slice(&boxed(b"mdat", &[0; 64]));
        file.extend_from_slice(&boxed(b"moov", &moov_content));
        let path = write(&dir, "clip.mp4", &file);
        let facts = build(&path, None).facts;
        assert!(
            facts.contains(&("Length".to_owned(), "2:05".to_owned())),
            "{facts:?}"
        );
        assert!(facts.contains(&("Picture".to_owned(), "1920 × 1080 pixels".to_owned())));
    }

    #[test]
    fn small_image() {
        let dir = crate::store::tests::temp_dir("preview-png");
        let path = dir.join("dot.png");
        image::RgbaImage::from_pixel(3, 2, image::Rgba([255, 0, 0, 255]))
            .save(&path)
            .unwrap();
        let preview = build(&path, None);
        let Body::Image(picture) = preview.body else {
            panic!("not an image");
        };
        assert_eq!(picture.resolution(), [3, 2]);
    }

    #[test]
    fn entities() {
        assert_eq!(
            unescape("a &lt;b&gt; &#65;&#x42; &bogus; &"),
            "a <b> AB &bogus; &"
        );
        assert_eq!(clock(59), "0:59");
        assert_eq!(clock(3725), "1:02:05");
    }
}

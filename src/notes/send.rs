//! Sending a note to one app. Runs on a short-lived thread (an API call can take a few
//! seconds); the clipboard is filled afterwards on the window's thread.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;

use super::http::send_json;
use super::note::Note;
use super::secrets;
use super::targets::{Method, Target, encode, shorten, valid_email};

/// The page as it looked when it was captured: RGBA pixels, bottom row first (the order
/// OpenGL reads them in).
pub struct Screenshot {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// What happened, for the Notes panel.
#[derive(Debug, Default)]
pub struct Outcome {
    pub message: String,
    /// Text to put on the clipboard (done on the window's thread).
    pub copy: Option<String>,
}

/// Your settings for one target (folder, vault name, space ID…).
pub type Fields = BTreeMap<String, String>;

/// Longest link handed to the system. Windows' link handler is the strictest.
const MAX_LINK: usize = if cfg!(windows) { 2000 } else { 30_000 };
/// Longest email body put in a `mailto:` link; mail programs cut longer ones.
const MAX_MAIL: usize = if cfg!(windows) { 1500 } else { 8000 };

pub fn send(
    target: &Target,
    note: &Note,
    fields: &Fields,
    screenshot: Option<&Screenshot>,
) -> Result<Outcome, String> {
    let get = |name: &str| {
        fields
            .get(name)
            .map(|v| v.trim().to_owned())
            .unwrap_or_default()
    };
    let need = |name: &str| {
        let value = get(name);
        if value.is_empty() {
            Err(format!(
                "fill in \"{}\" for {} first",
                super::targets::field_label(name),
                target.name
            ))
        } else {
            Ok(value)
        }
    };
    let token = || {
        secrets::load(&target.id)
            .ok_or_else(|| format!("save your {} token first (Settings below)", target.name))
    };
    match target.method {
        Method::Clipboard => Ok(Outcome {
            message: format!("Copied. Now paste it into {} (Ctrl+V).", target.name),
            copy: Some(note.body()),
        }),
        Method::Folder => {
            let folder = expand_home(&need("folder")?);
            let path = save_markdown(&folder, note, screenshot)?;
            Ok(Outcome {
                message: format!("Saved {}", path.display()),
                copy: None,
            })
        }
        Method::Url => {
            for field in target.fields() {
                need(&field)?;
            }
            let mut budget = 16_000;
            let (link, cut) = loop {
                let (link, cut) = target.fill_url(note, get, budget);
                if link.len() <= MAX_LINK || budget < 200 {
                    break (link, cut);
                }
                budget = budget * 2 / 3;
            };
            open(&link)?;
            Ok(if cut {
                Outcome {
                    message: format!(
                        "Opened {}. The page was too long for an app link, so the note there \
                         is shortened; the full note is on your clipboard to paste over it.",
                        target.name
                    ),
                    copy: Some(note.body()),
                }
            } else {
                Outcome {
                    message: format!("Sent to {}.", target.name),
                    copy: None,
                }
            })
        }
        Method::Email => {
            let to = if target.to.is_empty() {
                need("email")?
            } else {
                target.to.clone()
            };
            if !valid_email(&to) {
                return Err(format!("\"{to}\" is not an email address"));
            }
            let (body, cut) = shorten(&note.body(), MAX_MAIL);
            open(&format!(
                "mailto:{to}?subject={}&body={}",
                encode(&note.title),
                encode(&body)
            ))?;
            let mut message = format!(
                "Your mail program has an email to {to} ready. Press Send there to file it in {}.",
                target.name
            );
            if cut {
                message.push_str(" It was too long for an email link, so the full note is on your clipboard to paste into the email.");
            }
            Ok(Outcome {
                message,
                copy: cut.then(|| note.body()),
            })
        }
        Method::Joplin => {
            let token = token()?;
            let port = get("port").parse::<u16>().unwrap_or(41184);
            let url = format!("http://127.0.0.1:{port}/notes?token={}", encode(&token));
            send_json(
                "POST",
                &url,
                &[],
                &json!({
                    "title": note.title,
                    "body": body_without_title(note),
                    "source_url": note.url,
                }),
            )
            .map_err(|e| format!("Joplin: {e}"))?;
            Ok(sent(target))
        }
        Method::Notion => {
            let token = token()?;
            let page = notion_page_id(&need("page")?)
                .ok_or("the parent page should be a Notion page link or its 32-letter ID")?;
            send_json(
                "POST",
                "https://api.notion.com/v1/pages",
                &[
                    ("authorization", format!("Bearer {token}")),
                    ("notion-version", "2026-12-01".to_owned()),
                ],
                &json!({
                    "parent": { "page_id": page },
                    "markdown_version": "v2",
                    "markdown": shorten(&note.body(), 190_000).0,
                }),
            )
            .map_err(|e| format!("Notion: {e}"))?;
            Ok(sent(target))
        }
        Method::Anytype => {
            let token = token()?;
            let space = need("space")?;
            if !space.chars().all(|c| c.is_ascii_alphanumeric() || c == '.') {
                return Err("the space ID should only have letters, digits and dots".to_owned());
            }
            send_json(
                "POST",
                &format!("http://127.0.0.1:31009/v1/spaces/{space}/objects"),
                &[
                    ("authorization", format!("Bearer {token}")),
                    ("anytype-version", "2025-11-08".to_owned()),
                ],
                &json!({
                    "name": note.title,
                    "type_key": "page",
                    "body": body_without_title(note),
                }),
            )
            .map_err(|e| format!("Anytype: {e}"))?;
            Ok(sent(target))
        }
        Method::Capacities => {
            let token = token()?;
            let title: String = note.title.chars().take(500).collect();
            send_json(
                "POST",
                "https://api.capacities.io/save-weblink",
                &[("authorization", format!("Bearer {token}"))],
                &json!({
                    "spaceId": need("space")?,
                    "url": note.url,
                    "titleOverwrite": title,
                    "mdText": shorten(&body_without_title(note), 190_000).0,
                }),
            )
            .map_err(|e| format!("Capacities: {e}"))?;
            Ok(sent(target))
        }
        Method::AppleNotes => {
            apple_notes(note)?;
            Ok(sent(target))
        }
    }
}

fn sent(target: &Target) -> Outcome {
    Outcome {
        message: format!("Sent to {}.", target.name),
        copy: None,
    }
}

fn body_without_title(note: &Note) -> String {
    note.body_without_title()
}

/// `~/Notes` means the Notes folder in your home folder.
fn expand_home(path: &str) -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    match (path.strip_prefix("~/").or(path.strip_prefix("~\\")), home) {
        (Some(rest), Some(home)) => PathBuf::from(home).join(rest),
        _ => PathBuf::from(path),
    }
}

/// Write `<date> <title>.md` (and `.png` with the screenshot) into `folder`, never
/// replacing a file that is already there.
pub fn save_markdown(
    folder: &Path,
    note: &Note,
    screenshot: Option<&Screenshot>,
) -> Result<PathBuf, String> {
    if !folder.is_dir() {
        return Err(format!(
            "{} is not a folder that exists; check the path",
            folder.display()
        ));
    }
    let stem = note.file_stem();
    let mut name = stem.clone();
    let mut n = 2;
    while folder.join(format!("{name}.md")).exists() || folder.join(format!("{name}.png")).exists()
    {
        name = format!("{stem} ({n})");
        n += 1;
    }
    let image = match screenshot {
        Some(shot) => {
            let file = format!("{name}.png");
            write_png(&folder.join(&file), shot)?;
            Some(file)
        }
        None => None,
    };
    let path = folder.join(format!("{name}.md"));
    std::fs::write(&path, note.file_text(image.as_deref()))
        .map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    Ok(path)
}

fn write_png(path: &Path, shot: &Screenshot) -> Result<(), String> {
    let fail = |e: &dyn std::fmt::Display| format!("cannot save the screenshot: {e}");
    let file = std::fs::File::create(path).map_err(|e| fail(&e))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), shot.width, shot.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| fail(&e))?;
    // The frame is stored bottom row first (as OpenGL reads it); PNG wants the top row
    // first. Pages are opaque, so make the image opaque too, whatever the alpha says.
    let row = shot.width as usize * 4;
    let mut pixels = Vec::with_capacity(shot.rgba.len());
    for line in shot.rgba.chunks_exact(row).rev() {
        pixels.extend_from_slice(line);
    }
    for p in pixels.as_chunks_mut::<4>().0 {
        p[3] = 255;
    }
    writer.write_image_data(&pixels).map_err(|e| fail(&e))
}

/// The 32-character page ID from a Notion page link or ID, with dashes added.
pub fn notion_page_id(text: &str) -> Option<String> {
    let path = text.split(['?', '#']).next().unwrap_or_default();
    let hex: String = path.chars().filter(char::is_ascii_hexdigit).collect();
    let tail: String = path
        .chars()
        .rev()
        .filter(|c| *c != '-')
        .take_while(char::is_ascii_hexdigit)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let id = if tail.len() >= 32 {
        tail[tail.len() - 32..].to_owned()
    } else if hex.len() == 32 && path.len() <= 36 {
        hex
    } else {
        return None;
    };
    let id = id.to_ascii_lowercase();
    Some(format!(
        "{}-{}-{}-{}-{}",
        &id[..8],
        &id[8..12],
        &id[12..16],
        &id[16..20],
        &id[20..]
    ))
}

/// Hand a link to the operating system, which opens the app that owns it. The link is
/// passed as one argument, never through a shell, so nothing in it can run as a command.
fn open(link: &str) -> Result<(), String> {
    let mut command = if cfg!(windows) {
        let mut c = Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler").arg(link);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = Command::new("/usr/bin/open");
        c.arg(link);
        c
    } else {
        let mut c = Command::new("xdg-open");
        c.arg(link);
        c
    };
    command
        .spawn()
        .map(drop)
        .map_err(|e| format!("could not open the app: {e}"))
}

/// Make a note in Apple Notes with macOS's built-in `osascript`. The title and text are
/// passed as arguments, never pasted into the script, so a page cannot inject commands.
fn apple_notes(note: &Note) -> Result<(), String> {
    if !cfg!(target_os = "macos") {
        return Err("Apple Notes can only be reached on a Mac".to_owned());
    }
    let html = format!(
        "<h1>{}</h1>{}",
        html_escape(&note.title),
        markdown_to_simple_html(&body_without_title(note))
    );
    let output = Command::new("/usr/bin/osascript")
        .args([
            "-e",
            "on run argv",
            "-e",
            "tell application \"Notes\" to make new note with properties {name:item 1 of argv, body:item 2 of argv}",
            "-e",
            "end run",
            &note.title,
            &html,
        ])
        .output()
        .map_err(|e| format!("cannot run osascript: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "Apple Notes refused the note (allow the browser to control Notes in System \
             Settings > Privacy & Security > Automation): {}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    Ok(())
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Paragraphs and line breaks only: enough for Apple Notes to show the text cleanly.
fn markdown_to_simple_html(text: &str) -> String {
    text.split("\n\n")
        .filter(|p| !p.trim().is_empty())
        .map(|p| format!("<p>{}</p>", html_escape(p.trim()).replace('\n', "<br>")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn note() -> Note {
        Note {
            title: "Hello".into(),
            url: "https://example.com/".into(),
            markdown: "Text".into(),
            date: "2026-12-13".into(),
            time: "09:00".into(),
            ..Note::default()
        }
    }

    #[test]
    fn notion_ids_from_links() {
        let want = Some("0123456789abcdef0123456789abcdef".to_owned()).map(|s| {
            format!(
                "{}-{}-{}-{}-{}",
                &s[..8],
                &s[8..12],
                &s[12..16],
                &s[16..20],
                &s[20..]
            )
        });
        assert_eq!(
            notion_page_id(
                "https://www.notion.so/me/My-Page-0123456789abcdef0123456789ABCDEF?pvs=4"
            ),
            want
        );
        assert_eq!(notion_page_id("0123456789abcdef0123456789abcdef"), want);
        assert_eq!(notion_page_id("01234567-89ab-cdef-0123-456789abcdef"), want);
        assert_eq!(notion_page_id("https://www.notion.so/short-123"), None);
    }

    #[test]
    fn folder_export_never_overwrites() {
        let dir = std::env::temp_dir().join(format!("cb-notes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let shot = Screenshot {
            width: 2,
            height: 1,
            rgba: vec![255, 0, 0, 0, 0, 255, 0, 0],
        };
        let first = save_markdown(&dir, &note(), Some(&shot)).unwrap();
        let second = save_markdown(&dir, &note(), None).unwrap();
        assert_eq!(first.file_name().unwrap(), "2026-12-13 Hello.md");
        assert_eq!(second.file_name().unwrap(), "2026-12-13 Hello (2).md");
        let text = std::fs::read_to_string(&first).unwrap();
        assert!(text.contains("![Screenshot](2026-12-13%20Hello.png)"));
        assert!(dir.join("2026-12-13 Hello.png").exists());
        assert!(save_markdown(&dir.join("missing"), &note(), None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn body_without_title_drops_heading() {
        assert!(body_without_title(&note()).starts_with("Source: <https://example.com/>"));
    }
}

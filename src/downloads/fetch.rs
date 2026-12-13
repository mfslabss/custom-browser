//! The transfer itself: one short-lived thread per download, which streams the file to a
//! `.part` file next to where it will end up, then renames it. Nothing is held in memory
//! but the chunk being written, so files of any size work.
//!
//! http(s) uses the HTTP and TLS crates Servo already brings in (the same ones the plugin
//! installer uses), so this adds no dependencies. `file:` addresses are copied and `data:`
//! addresses decoded.
//!
//! A paused download keeps its `.part` file; resuming asks the server for the rest
//! (`Range`), guarded by `If-Range` so a file that changed on the server starts over
//! instead of being stitched together wrongly.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::mpsc::Sender;
use std::time::Duration;

use url::Url;

use super::names;

/// How long to wait for a server to start answering.
const ANSWER_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a transfer may stall before it fails (it can be resumed afterwards).
const STALL_TIMEOUT: Duration = Duration::from_secs(60);
const MAX_REDIRECTS: usize = 10;

/// Shared between the transfer thread and the window: how far along it is, and whether
/// to keep going.
#[derive(Debug, Default)]
pub struct Control {
    state: AtomicU8,
    pub received: AtomicU64,
    /// Total size in bytes, 0 while unknown.
    pub total: AtomicU64,
}

const RUN: u8 = 0;
const PAUSE: u8 = 1;
const CANCEL: u8 = 2;

impl Control {
    pub fn pause(&self) {
        self.state.store(PAUSE, Ordering::Relaxed);
    }

    pub fn cancel(&self) {
        self.state.store(CANCEL, Ordering::Relaxed);
    }

    fn state(&self) -> u8 {
        self.state.load(Ordering::Relaxed)
    }
}

/// Where a paused download left off.
#[derive(Debug, Clone)]
pub struct Resume {
    pub path: PathBuf,
    pub offset: u64,
    /// The `ETag` (or `Last-Modified`) of the file when it started, for `If-Range`.
    pub validator: Option<String>,
}

/// One download to run.
pub struct Job {
    pub id: u64,
    pub url: Url,
    pub referrer: Option<Url>,
    /// The `Cookie` header Servo would send for this address, so downloads behind a
    /// sign-in work.
    pub cookies: Option<String>,
    pub user_agent: String,
    /// The name the page gave the link (`<a download="...">`).
    pub suggested_name: Option<String>,
    pub folder: PathBuf,
    /// Paths of other downloads that are running, so two never pick the same name.
    pub taken: Vec<PathBuf>,
    /// Only download if the answer is a file to save, not a page to show (see
    /// [`is_download`]). Otherwise stop after the headers and say so.
    pub probe: bool,
    pub resume: Option<Resume>,
    pub control: Arc<Control>,
    /// A file the page made itself (its bytes and MIME type), saved as it is.
    pub bytes: Option<(Arc<Vec<u8>>, Option<String>)>,
}

/// What a transfer reports to the window.
#[derive(Debug)]
pub enum Event {
    /// The answer to a probe: is it a file to save?
    Probed {
        id: u64,
        download: bool,
    },
    /// The file is on its way.
    Started {
        id: u64,
        info: Started,
    },
    Finished {
        id: u64,
        outcome: Outcome,
    },
}

#[derive(Debug, Clone)]
pub struct Started {
    pub path: PathBuf,
    pub mime: Option<String>,
    pub total: Option<u64>,
    /// The server can send the rest later, so pausing keeps what arrived.
    pub resumable: bool,
    pub validator: Option<String>,
    /// The address after redirects.
    pub final_url: Url,
}

#[derive(Debug)]
pub enum Outcome {
    Done { path: PathBuf, size: u64 },
    Paused { received: u64 },
    Cancelled,
    Failed(String),
}

/// Run `job` on a new thread. `wake` is called after each event is sent.
pub fn spawn(job: Job, events: Sender<Event>, wake: Arc<dyn Fn() + Send + Sync>) {
    let spawned = std::thread::Builder::new()
        .name(format!("download-{}", job.id))
        .spawn({
            let events = events.clone();
            let wake = wake.clone();
            move || run(job, &events, &*wake)
        });
    if let Err(err) = spawned {
        eprintln!("downloads: cannot start a thread: {err}");
    }
}

fn run(job: Job, events: &Sender<Event>, wake: &dyn Fn()) {
    let id = job.id;
    let probed = std::cell::Cell::new(false);
    let send = |event: Event| {
        if matches!(event, Event::Probed { .. }) {
            probed.set(true);
        }
        let _ = events.send(event);
        wake();
    };
    let outcome = match job.url.scheme() {
        _ if job.bytes.is_some() => {
            let (bytes, mime) = job.bytes.clone().expect("checked");
            save_bytes(&job, &send, &bytes, mime)
        }
        "http" | "https" => http(&job, &send),
        "file" => copy_file(&job, &send),
        "data" => data_url(&job, &send),
        other => Err(format!("{other}: addresses can't be downloaded")),
    };
    let outcome = match outcome {
        Ok(Some(outcome)) => outcome,
        // A probe that found a page: nothing more to say.
        Ok(None) => return,
        Err(err) => {
            if job.probe && !probed.get() {
                // Let Servo try the address itself; it will show the problem.
                send(Event::Probed {
                    id,
                    download: false,
                });
                return;
            }
            Outcome::Failed(err)
        }
    };
    send(Event::Finished { id, outcome });
}

/// Should the browser save this answer rather than show it? Yes when the server says so
/// (`Content-Disposition: attachment`), or when the type is one Servo can't show in a tab
/// (Servo shows "Unknown content type" for those). Pages, text, JSON and pictures Servo
/// can draw stay in the tab, as in other browsers. Servo is built without a media
/// backend here, so audio and video are saved too.
pub fn is_download(content_type: Option<&str>, disposition: Option<&[u8]>) -> bool {
    if disposition.is_some_and(|d| names::parse_disposition(d).attachment) {
        return true;
    }
    let Some(mime) = content_type.map(super::kinds::essence) else {
        // No type: let Servo sniff it; if it can't show it, the catch-all saves it.
        return false;
    };
    !servo_shows(&mime)
}

/// The MIME types Servo 0.9 draws in a tab (its `MimeClassifier::get_media_type`), less
/// the pictures it can't decode and audio and video, which it can't play in this build.
pub fn servo_shows(mime: &str) -> bool {
    let mime = super::kinds::essence(mime);
    if mime.is_empty() {
        return true;
    }
    let (kind, sub) = mime.split_once('/').unwrap_or((mime.as_str(), ""));
    match kind {
        "image" => matches!(
            sub,
            "png"
                | "jpeg"
                | "jpg"
                | "pjpeg"
                | "gif"
                | "webp"
                | "bmp"
                | "x-icon"
                | "vnd.microsoft.icon"
                | "svg+xml"
        ),
        "text" => {
            matches!(
                sub,
                "html" | "plain" | "vtt" | "css" | "xml" | "json" | "javascript" | "ecmascript"
            ) || sub.starts_with("javascript")
        }
        "application" => {
            matches!(
                sub,
                "xml" | "json" | "javascript" | "x-javascript" | "ecmascript" | "x-ecmascript"
            ) || sub.ends_with("+xml")
                || sub.ends_with("+json")
        }
        _ => sub.ends_with("+xml") || sub.ends_with("+json"),
    }
}

/// The body of an answer, chunk by chunk.
type Body = hyper::body::Incoming;

fn http(job: &Job, send: &dyn Fn(Event)) -> Result<Option<Outcome>, String> {
    use http_body_util::Empty;
    use hyper::body::Bytes;
    use hyper::header;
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
            .https_or_http()
            .enable_http1()
            .build();
        let client = Client::builder(TokioExecutor::new()).build::<_, Empty<Bytes>>(https);
        let mut url = job.url.clone();
        let mut referrer = job.referrer.clone();
        for _ in 0..=MAX_REDIRECTS {
            let mut request = hyper::Request::get(url.as_str())
                .header(header::USER_AGENT, &job.user_agent)
                .header(header::ACCEPT, "*/*")
                // The file as it is, so its size and resuming work.
                .header(header::ACCEPT_ENCODING, "identity");
            if let Some(referrer) = &referrer
                && referrer.scheme() == "https"
                && url.scheme() == "https"
            {
                // Only the origin, as browsers send by default across sites.
                request = request.header(header::REFERER, referrer.origin().ascii_serialization());
            }
            // Cookies were looked up for the first address only.
            if url == job.url
                && let Some(cookies) = job.cookies.as_deref().filter(|c| !c.is_empty())
            {
                request = request.header(header::COOKIE, cookies);
            }
            if let Some(resume) = &job.resume {
                request = request.header(header::RANGE, format!("bytes={}-", resume.offset));
                if let Some(validator) = &resume.validator {
                    request = request.header(header::IF_RANGE, validator);
                }
            }
            let request = request.body(Empty::new()).map_err(|e| e.to_string())?;
            let response = tokio::time::timeout(ANSWER_TIMEOUT, client.request(request))
                .await
                .map_err(|_| format!("{} did not answer", host(&url)))?
                .map_err(|e| format!("cannot reach {}: {}", host(&url), error_chain(&e)))?;
            let status = response.status();
            let headers = response.headers();
            if status.is_redirection() && status != hyper::StatusCode::NOT_MODIFIED {
                if job.probe {
                    // Servo follows it and asks again for the new address.
                    send(Event::Probed {
                        id: job.id,
                        download: false,
                    });
                    return Ok(None);
                }
                let location = headers
                    .get(header::LOCATION)
                    .and_then(|l| l.to_str().ok())
                    .ok_or_else(|| format!("{} redirected without saying where", host(&url)))?;
                referrer = Some(url.clone());
                url = url.join(location).map_err(|e| e.to_string())?;
                continue;
            }
            let content_type = headers
                .get(header::CONTENT_TYPE)
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let disposition = headers
                .get(header::CONTENT_DISPOSITION)
                .map(|v| v.as_bytes().to_vec());
            if job.probe {
                let download = status.is_success()
                    && is_download(content_type.as_deref(), disposition.as_deref());
                send(Event::Probed {
                    id: job.id,
                    download,
                });
                if !download {
                    return Ok(None);
                }
            }
            if status == hyper::StatusCode::RANGE_NOT_SATISFIABLE
                && let Some(resume) = &job.resume
            {
                // Everything had already arrived.
                return finish(job, &resume.path, resume.offset).map(Some);
            }
            if !status.is_success() {
                return Err(format!(
                    "{} answered {} {}",
                    host(&url),
                    status.as_u16(),
                    status.canonical_reason().unwrap_or("")
                ));
            }
            let length = headers
                .get(header::CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok());
            let validator = headers
                .get(header::ETAG)
                .filter(|v| !v.as_bytes().starts_with(b"W/"))
                .or_else(|| headers.get(header::LAST_MODIFIED))
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
            let accepts_ranges = headers
                .get(header::ACCEPT_RANGES)
                .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"bytes"));
            let partial = status == hyper::StatusCode::PARTIAL_CONTENT;

            // Where to write, and from which byte.
            let (path, offset) = match (&job.resume, partial) {
                (Some(resume), true) => (resume.path.clone(), resume.offset),
                // The server sent the whole file again (it changed, or it can't resume).
                (Some(resume), false) => (resume.path.clone(), 0),
                (None, _) => {
                    let disposition = disposition
                        .as_deref()
                        .map(names::parse_disposition)
                        .and_then(|d| d.filename);
                    let name = names::choose(
                        disposition.as_deref(),
                        job.suggested_name.as_deref(),
                        &url,
                        content_type.as_deref(),
                    );
                    std::fs::create_dir_all(&job.folder).map_err(|e| {
                        format!("cannot make the folder {}: {e}", job.folder.display())
                    })?;
                    (names::unique_path(&job.folder, &name, &job.taken), 0)
                }
            };
            let total = length.map(|l| l + offset);
            job.control
                .total
                .store(total.unwrap_or(0), Ordering::Relaxed);
            job.control.received.store(offset, Ordering::Relaxed);
            send(Event::Started {
                id: job.id,
                info: Started {
                    path: path.clone(),
                    mime: content_type,
                    total,
                    resumable: (accepts_ranges || partial) && validator.is_some(),
                    validator,
                    final_url: url.clone(),
                },
            });
            return stream(job, response.into_body(), &path, offset, total)
                .await
                .map(Some);
        }
        Err(format!("{} redirected too many times", host(&job.url)))
    })
}

/// Write the body to `<path>.part`, starting at `offset`.
async fn stream(
    job: &Job,
    mut body: Body,
    path: &Path,
    offset: u64,
    total: Option<u64>,
) -> Result<Outcome, String> {
    use http_body_util::BodyExt;

    let part = names::part_path(path);
    let mut file = open_part(&part, offset)?;
    let mut received = offset;
    loop {
        match job.control.state() {
            PAUSE => {
                file.flush().map_err(|e| write_error(&part, &e))?;
                return Ok(Outcome::Paused { received });
            }
            CANCEL => {
                drop(file);
                let _ = std::fs::remove_file(&part);
                return Ok(Outcome::Cancelled);
            }
            _ => {}
        }
        let frame = tokio::time::timeout(STALL_TIMEOUT, body.frame())
            .await
            .map_err(|_| "the server stopped sending (try Resume)".to_owned())?;
        let Some(frame) = frame else { break };
        let frame = frame.map_err(|e| format!("the download broke off: {}", error_chain(&e)))?;
        if let Ok(data) = frame.into_data() {
            file.write_all(&data).map_err(|e| write_error(&part, &e))?;
            received += data.len() as u64;
            job.control.received.store(received, Ordering::Relaxed);
        }
    }
    file.flush().map_err(|e| write_error(&part, &e))?;
    drop(file);
    if let Some(total) = total
        && received < total
    {
        return Err(format!(
            "the download broke off at {} of {} (try Resume)",
            super::size_text(received),
            super::size_text(total)
        ));
    }
    finish(job, path, received)
}

fn open_part(part: &Path, offset: u64) -> Result<std::io::BufWriter<std::fs::File>, String> {
    let file = if offset > 0 {
        let file = std::fs::OpenOptions::new()
            .write(true)
            .open(part)
            .map_err(|e| write_error(part, &e))?;
        // Drop anything past what was counted (a write cut short by a crash).
        file.set_len(offset).map_err(|e| write_error(part, &e))?;
        let mut file = file;
        std::io::Seek::seek(&mut file, std::io::SeekFrom::End(0))
            .map_err(|e| write_error(part, &e))?;
        file
    } else {
        std::fs::File::create(part).map_err(|e| write_error(part, &e))?
    };
    Ok(std::io::BufWriter::with_capacity(256 * 1024, file))
}

fn write_error(path: &Path, err: &std::io::Error) -> String {
    format!("cannot write {}: {err}", path.display())
}

/// Move the finished `.part` file into place (choosing a new name if one appeared there
/// meanwhile) and mark it as downloaded from the internet.
fn finish(job: &Job, path: &Path, size: u64) -> Result<Outcome, String> {
    let part = names::part_path(path);
    let mut target = path.to_path_buf();
    if target.exists() {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        target = names::unique_path(path.parent().unwrap_or(Path::new(".")), &name, &[]);
    }
    std::fs::rename(&part, &target)
        .map_err(|e| format!("cannot move the finished file into place: {e}"))?;
    super::mark::from_internet(&target, &job.url, job.referrer.as_ref());
    Ok(Outcome::Done { path: target, size })
}

/// `file:` addresses: copy the file.
fn copy_file(job: &Job, send: &dyn Fn(Event)) -> Result<Option<Outcome>, String> {
    let source = job
        .url
        .to_file_path()
        .map_err(|()| "not a file on this computer".to_owned())?;
    let mut input = std::fs::File::open(&source)
        .map_err(|e| format!("cannot read {}: {e}", source.display()))?;
    let total = input.metadata().map(|m| m.len()).ok();
    let name = names::choose(
        None,
        job.suggested_name.as_deref(),
        &job.url,
        super::kinds::by_name(&source.to_string_lossy()).map(|k| k.mime),
    );
    std::fs::create_dir_all(&job.folder).map_err(|e| e.to_string())?;
    let path = names::unique_path(&job.folder, &name, &job.taken);
    job.control
        .total
        .store(total.unwrap_or(0), Ordering::Relaxed);
    send(Event::Started {
        id: job.id,
        info: Started {
            path: path.clone(),
            mime: super::kinds::by_name(&name).map(|k| k.mime.to_owned()),
            total,
            resumable: false,
            validator: None,
            final_url: job.url.clone(),
        },
    });
    let part = names::part_path(&path);
    let mut output = open_part(&part, 0)?;
    let mut buffer = vec![0; 256 * 1024];
    let mut received = 0;
    loop {
        if job.control.state() != RUN {
            drop(output);
            let _ = std::fs::remove_file(&part);
            return Ok(Some(Outcome::Cancelled));
        }
        let n = std::io::Read::read(&mut input, &mut buffer).map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        output
            .write_all(&buffer[..n])
            .map_err(|e| write_error(&part, &e))?;
        received += n as u64;
        job.control.received.store(received, Ordering::Relaxed);
    }
    output.flush().map_err(|e| write_error(&part, &e))?;
    drop(output);
    finish(job, &path, received).map(Some)
}

/// `data:` addresses: the file is in the address itself.
fn data_url(job: &Job, send: &dyn Fn(Event)) -> Result<Option<Outcome>, String> {
    let parsed = data_url::DataUrl::process(job.url.as_str())
        .map_err(|_| "this data: address is not valid".to_owned())?;
    let mime = parsed.mime_type().to_string();
    let (bytes, _) = parsed
        .decode_to_vec()
        .map_err(|_| "this data: address is not valid".to_owned())?;
    save_bytes(job, send, &bytes, Some(mime))
}

/// Save bytes that are already here (from a data: address or the page).
fn save_bytes(
    job: &Job,
    send: &dyn Fn(Event),
    bytes: &[u8],
    mime: Option<String>,
) -> Result<Option<Outcome>, String> {
    let name = names::choose(
        None,
        job.suggested_name.as_deref(),
        &job.url,
        mime.as_deref(),
    );
    std::fs::create_dir_all(&job.folder).map_err(|e| e.to_string())?;
    let path = names::unique_path(&job.folder, &name, &job.taken);
    let size = bytes.len() as u64;
    job.control.total.store(size, Ordering::Relaxed);
    send(Event::Started {
        id: job.id,
        info: Started {
            path: path.clone(),
            mime,
            total: Some(size),
            resumable: false,
            validator: None,
            final_url: job.url.clone(),
        },
    });
    let part = names::part_path(&path);
    std::fs::write(&part, bytes).map_err(|e| write_error(&part, &e))?;
    job.control.received.store(size, Ordering::Relaxed);
    finish(job, &path, size).map(Some)
}

fn host(url: &Url) -> String {
    url.host_str().unwrap_or("the server").to_owned()
}

/// An error with its causes, for errors whose top line says little ("client error").
fn error_chain(err: &dyn std::error::Error) -> String {
    let mut text = err.to_string();
    let mut source = err.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_downloads() {
        assert!(is_download(Some("application/zip"), None));
        assert!(is_download(Some("application/octet-stream"), None));
        assert!(is_download(Some("application/pdf"), None));
        assert!(is_download(Some("video/mp4"), None));
        assert!(is_download(Some("image/avif"), None));
        assert!(is_download(Some("image/heic"), None));
        assert!(is_download(Some("font/woff2"), None));
        assert!(!is_download(Some("text/html; charset=utf-8"), None));
        assert!(!is_download(Some("image/png"), None));
        assert!(!is_download(Some("application/json"), None));
        assert!(!is_download(Some("text/plain"), None));
        assert!(!is_download(Some("application/xhtml+xml"), None));
        assert!(is_download(Some("text/csv"), None));
        assert!(is_download(Some("text/markdown"), None));
        assert!(is_download(Some("text/calendar"), None));
        assert!(!is_download(None, None));
        assert!(is_download(
            Some("text/plain"),
            Some(b"attachment; filename=notes.txt")
        ));
        assert!(!is_download(
            Some("image/png"),
            Some(b"inline; filename=a.png")
        ));
    }
}

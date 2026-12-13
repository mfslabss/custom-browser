//! Downloads: saving files from the web to a folder, with a list of them (the Downloads
//! panel, Ctrl+J) and a preview.
//!
//! Servo 0.9 has no downloads of its own: for a file it can't show it draws a page that
//! says "Unknown content type", and it ignores `Content-Disposition` and `<a download>`.
//! So the browser catches files itself, in three ways:
//!
//! 1. **Before loading** ([`should_probe`]): when a tab is about to open an address that
//!    looks like a file (`.zip`, `.exe`, `.pdf`, `?download=1`...), Servo hands the
//!    request over (`WebViewDelegate::load_web_resource`). A transfer asks the server
//!    for it; if the answer is a file to save (see [`fetch::is_download`]), the tab is told
//!    "204 No Content" so it stays on its page, and the same answer is streamed to disk.
//!    Otherwise the transfer stops and Servo loads the page as usual.
//! 2. **After loading**: if a page turns out to be Servo's "Unknown content type" page,
//!    the tab goes back and the address is downloaded instead (catches files at
//!    addresses that don't look like files).
//! 3. **Download links**: a small script in every page turns clicks on `<a download>`
//!    links (and the `a.click()` that sites use to save generated files) into downloads,
//!    including `blob:` and `data:` files made by the page.
//!
//! Any file type downloads; nothing is blocked by its type. Programs and scripts get a
//! warning and are never opened without a second click, and nothing is ever run
//! automatically. Finished files are marked as downloaded from the internet (see
//! [`mark`]) so Windows SmartScreen and macOS Gatekeeper still check them.
//!
//! Nothing runs while no download is going: each transfer is a thread that ends with it,
//! and previews are made on a short-lived thread when one is opened.

pub mod fetch;
pub mod kinds;
pub mod mark;
pub mod names;
pub mod panel;
pub mod preview;
pub mod settings;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use url::Url;

use crate::store::{self, SaveTimer};
use fetch::{Control, Event, Job, Outcome};

/// The file in the data folder that lists downloads between runs.
const LIST_FILE: &str = "downloads.json";
/// Most downloads remembered.
const MAX_ITEMS: usize = 500;
/// Largest file a page may hand over directly (a `blob:` file made by the page).
const MAX_PAGE_FILE: usize = 128 * 1024 * 1024;

/// Something the tabs asked for, collected by the browser and handed to [`Downloads`].
pub enum Request {
    /// A tab is about to load an address that may be a file; hold the load until the
    /// server's answer shows what it is.
    Probe {
        load: servo::WebResourceLoad,
        cookies: Option<String>,
    },
    /// Save this address.
    Save {
        url: Url,
        referrer: Option<Url>,
        name: Option<String>,
        cookies: Option<String>,
    },
    /// A download that could not even start: listed with the reason.
    Failed {
        url: Url,
        name: Option<String>,
        reason: String,
    },
    /// Save a file the page made itself (a `blob:` address).
    Bytes {
        bytes: Vec<u8>,
        name: Option<String>,
        mime: Option<String>,
        page: Option<Url>,
    },
}

/// Whether a load is worth asking the server about before Servo loads it: a top-level
/// page load with GET over http(s), at an address that looks like a file Servo can't
/// show, or that asks for a download in its query. Other addresses load straight away,
/// so ordinary browsing never waits.
pub fn should_probe(request: &servo::WebResourceRequest) -> bool {
    let url = request.url.as_url();
    request.is_for_main_frame
        && request.method == hyper::Method::GET
        && matches!(url.scheme(), "http" | "https")
        && looks_like_file(url)
}

/// Extensions of addresses that are pages made by a server, whatever they end in.
const PAGE_EXTENSIONS: &[&str] = &[
    "html", "htm", "xhtml", "shtml", "php", "asp", "aspx", "jsp", "jspx", "cfm", "cgi", "do",
    "action", "pl",
];

/// The address ends in a file name Servo can't show, or its query asks for a download.
pub fn looks_like_file(url: &Url) -> bool {
    let asks = url.query_pairs().any(|(key, value)| {
        let key = key.to_ascii_lowercase();
        key == "download"
            || key == "attachment"
            || key == "response-content-disposition"
            || (key == "dl" && value == "1")
    });
    if asks {
        return true;
    }
    let name = names::name_from_url(url);
    let Some(ext) = kinds::extension(&name) else {
        return false;
    };
    if PAGE_EXTENSIONS.contains(&ext.as_str()) {
        return false;
    }
    match kinds::by_name(&name) {
        Some(kind) => !fetch::servo_shows(kind.mime),
        // An extension the table doesn't know: ask, it's cheap and only happens then.
        // (Not version numbers like "v1.2".)
        None => {
            ext.chars().all(|c| c.is_ascii_alphanumeric())
                && ext.chars().any(|c| c.is_ascii_alphabetic())
        }
    }
}

/// The script added to every page: catches download links. Messages go to the browser
/// through the console, the one channel from pages to the browser Servo offers. A page
/// could fake them, but it could just as well link to a file, and downloads are never
/// opened automatically.
pub const PAGE_SCRIPT: &str = include_str!("page.js");
/// Starts every message from [`PAGE_SCRIPT`].
const MARK: &str = "\u{2063}custom-browser-download ";

/// Files being handed over by a page in pieces.
struct PageFile {
    name: Option<String>,
    mime: Option<String>,
    bytes: Vec<u8>,
}

/// Read a console message from [`PAGE_SCRIPT`]. Returns a request once a download is
/// complete; pieces of a page file are collected in `pending`.
fn read_page_message(
    message: &str,
    page: Option<&Url>,
    pending: &mut HashMap<String, PageFile>,
) -> Option<Request> {
    use base64::Engine;
    let rest = message.strip_prefix(MARK)?;
    let (kind, body) = rest.split_once(' ').unwrap_or((rest, ""));
    match kind {
        "link" => {
            let value: serde_json::Value = serde_json::from_str(body).ok()?;
            let url = page
                .and_then(|p| p.join(value["url"].as_str()?).ok())
                .or_else(|| Url::parse(value["url"].as_str()?).ok())?;
            let name = value["name"]
                .as_str()
                .filter(|n| !n.is_empty())
                .map(str::to_owned);
            Some(Request::Save {
                url,
                referrer: page.cloned(),
                name,
                cookies: None,
            })
        }
        "start" => {
            let value: serde_json::Value = serde_json::from_str(body).ok()?;
            let id = value["id"].as_str()?.to_owned();
            if pending.len() < 8 {
                pending.insert(
                    id,
                    PageFile {
                        name: value["name"]
                            .as_str()
                            .filter(|n| !n.is_empty())
                            .map(str::to_owned),
                        mime: value["type"]
                            .as_str()
                            .filter(|n| !n.is_empty())
                            .map(str::to_owned),
                        bytes: Vec::new(),
                    },
                );
            }
            None
        }
        "chunk" => {
            let (id, data) = body.split_once(' ')?;
            let file = pending.get_mut(id)?;
            let decoded = base64::engine::general_purpose::STANDARD.decode(data).ok();
            match decoded {
                Some(bytes) if file.bytes.len() + bytes.len() <= MAX_PAGE_FILE => {
                    file.bytes.extend_from_slice(&bytes)
                }
                _ => {
                    pending.remove(id);
                }
            }
            None
        }
        "failed" => {
            let value: serde_json::Value = serde_json::from_str(body).ok()?;
            Some(Request::Failed {
                url: Url::parse(value["url"].as_str()?).ok()?,
                name: value["name"]
                    .as_str()
                    .filter(|n| !n.is_empty())
                    .map(str::to_owned),
                reason: "the page made this file, and it can't be saved once it has been \
                         opened in a tab"
                    .to_owned(),
            })
        }
        "end" => {
            let file = pending.remove(body.trim())?;
            Some(Request::Bytes {
                bytes: file.bytes,
                name: file.name,
                mime: file.mime,
                page: page.cloned(),
            })
        }
        _ => None,
    }
}

/// Collects console messages from pages into download requests.
#[derive(Default)]
pub struct PageMessages {
    pending: HashMap<String, PageFile>,
}

impl PageMessages {
    /// Returns true if the message was for downloads (and should not be printed).
    pub fn read(&mut self, message: &str, page: Option<&Url>, out: &mut Vec<Request>) -> bool {
        if !message.starts_with(MARK) {
            return false;
        }
        if let Some(request) = read_page_message(message, page, &mut self.pending) {
            out.push(request);
        }
        true
    }
}

/// The script that tells whether a tab is showing Servo's page for a file it couldn't
/// show. Returns the file's MIME type, or null.
pub const UNKNOWN_CONTENT_CHECK: &str = "(function(){var b=document.body;\
if(!b||document.title||b.children.length!==1)return null;\
var m=/^(?:Unknown content type|Unable to load font with content type) \\((.*)\\)\\.$/.exec(b.textContent.trim());\
if(!m)return null;\
if(location.protocol==='blob:'&&window.__customBrowserDownloads){window.__customBrowserDownloads.blob(location.href,'',true);return 'blob';}\
return m[1]})()";

/// The text for a number of bytes: "512 bytes", "1.5 KB", "23.4 MB", "4.70 GB".
pub fn size_text(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let b = bytes as f64;
    if b < KB {
        format!("{bytes} bytes")
    } else if b < KB * KB {
        format!("{:.1} KB", b / KB)
    } else if b < KB * KB * KB {
        format!("{:.1} MB", b / KB / KB)
    } else {
        format!("{:.2} GB", b / KB / KB / KB)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", content = "reason", rename_all = "lowercase")]
pub enum State {
    /// Waiting for the server to say whether this is a file (not shown in the list).
    Checking,
    Running,
    Paused,
    Done,
    Failed(String),
    Cancelled,
}

/// One download, as listed in the panel and saved between runs.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Item {
    #[serde(skip)]
    pub id: u64,
    pub url: Url,
    #[serde(default)]
    pub referrer: Option<Url>,
    /// The file name (also while it is still on its way).
    pub name: String,
    /// Where it is (or will be) saved.
    #[serde(default)]
    pub path: Option<PathBuf>,
    #[serde(default)]
    pub mime: Option<String>,
    #[serde(flatten)]
    pub state: State,
    #[serde(default)]
    pub total: Option<u64>,
    #[serde(default)]
    pub received: u64,
    /// Seconds since 1970 when it started.
    pub started: u64,
    #[serde(default)]
    pub resumable: bool,
    #[serde(default)]
    pub validator: Option<String>,
    #[serde(default)]
    pub suggested_name: Option<String>,
    #[serde(skip)]
    pub control: Option<Arc<Control>>,
    /// Speed, worked out while drawing: bytes and time at the last look, and bytes/s.
    #[serde(skip)]
    pub speed: Option<(u64, Instant, f64)>,
    /// Page file contents, kept until written (for "Try again").
    #[serde(skip)]
    bytes: Option<Arc<Vec<u8>>>,
}

impl Item {
    /// Bytes received so far (live while running).
    pub fn received(&self) -> u64 {
        match (&self.state, &self.control) {
            (State::Running, Some(control)) => control.received.load(Ordering::Relaxed),
            _ => self.received,
        }
    }

    /// The total size, if known (live while running).
    pub fn total(&self) -> Option<u64> {
        match (&self.state, &self.control) {
            (State::Running, Some(control)) => {
                Some(control.total.load(Ordering::Relaxed)).filter(|t| *t > 0)
            }
            _ => self.total,
        }
    }

    pub fn kind(&self) -> Option<&'static kinds::Kind> {
        kinds::by_name(&self.name).or_else(|| self.mime.as_deref().and_then(kinds::by_mime))
    }

    pub fn risky(&self) -> bool {
        kinds::is_risky(&self.name)
    }

    /// The site it came from, for the list.
    pub fn site(&self) -> String {
        match self.url.scheme() {
            "data" => "made by the page".to_owned(),
            "file" => "this computer".to_owned(),
            _ => self.url.host_str().unwrap_or("").to_owned(),
        }
    }
}

/// All downloads, and the transfers running for them. Lives on the main thread.
pub struct Downloads {
    pub items: Vec<Item>,
    pub settings: settings::Settings,
    settings_path: PathBuf,
    /// Problem with the settings file, shown in the panel.
    pub settings_error: Option<String>,
    list_path: PathBuf,
    save: SaveTimer,
    next_id: u64,
    events_tx: Sender<Event>,
    events_rx: Receiver<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
    /// Tab loads waiting for a probe's answer.
    probes: HashMap<u64, servo::WebResourceLoad>,
    user_agent: String,
    pub panel: panel::Panel,
}

impl Downloads {
    /// Load the settings and the list. `wake` wakes the window when a transfer has news.
    pub fn load(data_dir: &Path, wake: impl Fn() + Send + Sync + 'static) -> Self {
        let settings_path = settings::path();
        let (settings, settings_error) = settings::load(&settings_path);
        let list_path = data_dir.join(LIST_FILE);
        let (mut items, list_error): (Vec<Item>, _) = store::load(&list_path);
        if let Some(err) = list_error {
            eprintln!("downloads: {err}");
        }
        let mut next_id = 1;
        for item in &mut items {
            item.id = next_id;
            next_id += 1;
            // A download that was going when the browser closed.
            if matches!(item.state, State::Running | State::Checking) {
                item.state = if item.resumable {
                    State::Paused
                } else {
                    State::Failed("the browser was closed".to_owned())
                };
            }
        }
        let (events_tx, events_rx) = channel();
        Self {
            items,
            settings,
            settings_path,
            settings_error,
            list_path,
            save: SaveTimer::default(),
            next_id,
            events_tx,
            events_rx,
            wake: Arc::new(wake),
            probes: HashMap::new(),
            user_agent: servo::UserAgentPlatform::default().to_user_agent_string(),
            panel: panel::Panel::default(),
        }
    }

    pub fn folder(&self) -> PathBuf {
        self.settings.folder()
    }

    /// Change the download folder (an empty path means the system's Downloads folder).
    pub fn set_folder(&mut self, folder: &str) {
        self.settings.folder = folder.trim().to_owned();
        match settings::save(&self.settings_path, &self.settings) {
            Ok(()) => self.settings_error = None,
            Err(err) => self.settings_error = Some(err),
        }
    }

    /// A download is going, so the window should keep its readout fresh.
    pub fn any_running(&self) -> bool {
        self.items.iter().any(|i| i.state == State::Running)
    }

    /// Percent done of all running downloads with a known size, for the toolbar.
    pub fn progress(&self) -> Option<(usize, Option<u8>)> {
        let running: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| i.state == State::Running)
            .collect();
        if running.is_empty() {
            return None;
        }
        let (done, total) = running
            .iter()
            .filter_map(|i| Some((i.received(), i.total()?)))
            .fold((0, 0), |(d, t), (r, s)| (d + r, t + s));
        let percent = (total > 0).then(|| (done * 100 / total).min(100) as u8);
        Some((running.len(), percent))
    }

    /// Handle requests from the tabs.
    pub fn handle(&mut self, requests: Vec<Request>) {
        for request in requests {
            match request {
                Request::Probe { load, cookies } => {
                    let url = load.request().url.clone().into_url();
                    let referrer = load.request().referrer_url.clone().map(|u| u.into_url());
                    let id = self.add(url, referrer, None, State::Checking, None);
                    self.probes.insert(id, load);
                    self.start(id, cookies, true);
                }
                Request::Save {
                    url,
                    referrer,
                    name,
                    cookies,
                } => {
                    if !matches!(url.scheme(), "http" | "https" | "file" | "data") {
                        eprintln!("downloads: can't save {} addresses", url.scheme());
                        continue;
                    }
                    let id = self.add(url, referrer, name, State::Running, None);
                    self.start(id, cookies, false);
                    self.panel.open = true;
                }
                Request::Failed { url, name, reason } => {
                    eprintln!("download failed: {reason}");
                    self.add(url, None, name, State::Failed(reason), None);
                    self.panel.open = true;
                    self.save.changed();
                }
                Request::Bytes {
                    bytes,
                    name,
                    mime,
                    page,
                } => {
                    // Stand in a data: address, so the list shows something meaningful.
                    let url = Url::parse("data:,").expect("valid");
                    let id = self.add(url, page, name, State::Running, Some(Arc::new(bytes)));
                    if let Some(item) = self.get_mut(id) {
                        item.mime = mime;
                    }
                    self.start(id, None, false);
                    self.panel.open = true;
                }
            }
        }
    }

    fn add(
        &mut self,
        url: Url,
        referrer: Option<Url>,
        name: Option<String>,
        state: State,
        bytes: Option<Arc<Vec<u8>>>,
    ) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        let shown = names::choose(None, name.as_deref(), &url, None);
        self.items.push(Item {
            id,
            url,
            referrer,
            name: shown,
            path: None,
            mime: None,
            state,
            total: None,
            received: 0,
            started: store::now(),
            resumable: false,
            validator: None,
            suggested_name: name,
            control: None,
            speed: None,
            bytes,
        });
        if self.items.len() > MAX_ITEMS
            && let Some(old) = self
                .items
                .iter()
                .position(|i| !matches!(i.state, State::Running | State::Checking))
        {
            self.items.remove(old);
        }
        id
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut Item> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// Paths other downloads are using, so a new one picks a different name.
    fn taken_paths(&self) -> Vec<PathBuf> {
        self.items
            .iter()
            .filter(|i| matches!(i.state, State::Running | State::Paused))
            .filter_map(|i| i.path.clone())
            .collect()
    }

    /// Start (or resume) the transfer for an item.
    fn start(&mut self, id: u64, cookies: Option<String>, probe: bool) {
        let folder = self.folder();
        let taken = self.taken_paths();
        let user_agent = self.user_agent.clone();
        let Some(item) = self.get_mut(id) else { return };
        let control = Arc::new(Control::default());
        let resume = match (&item.state, &item.path) {
            (State::Paused, Some(path)) if item.resumable && item.received > 0 => {
                Some(fetch::Resume {
                    path: path.clone(),
                    offset: item.received,
                    validator: item.validator.clone(),
                })
            }
            _ => None,
        };
        if resume.is_none() {
            item.received = 0;
            item.total = None;
        }
        if item.state != State::Checking {
            item.state = State::Running;
        }
        item.control = Some(control.clone());
        item.speed = None;
        let job = Job {
            id,
            url: item.url.clone(),
            referrer: item.referrer.clone(),
            cookies,
            user_agent,
            suggested_name: item.suggested_name.clone(),
            folder,
            taken,
            probe,
            resume,
            control,
            bytes: item.bytes.clone().map(|b| (b, item.mime.clone())),
        };
        fetch::spawn(job, self.events_tx.clone(), self.wake.clone());
        self.save.changed();
    }

    /// Take in news from the transfers. Returns true if anything changed.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.events_rx.try_recv() {
            changed = true;
            match event {
                Event::Probed { id, download } => {
                    let Some(load) = self.probes.remove(&id) else {
                        continue;
                    };
                    if download {
                        // Keep the tab on its page; the transfer goes on.
                        let url = load.request().url.clone().into_url();
                        let response = servo::WebResourceResponse::new(url)
                            .status_code(hyper::StatusCode::NO_CONTENT)
                            .status_message(b"No Content".to_vec());
                        load.intercept(response).finish();
                        if let Some(item) = self.get_mut(id) {
                            item.state = State::Running;
                        }
                        self.panel.open = true;
                    } else {
                        // Dropping the load lets Servo fetch the page itself.
                        drop(load);
                        self.items.retain(|i| i.id != id);
                    }
                }
                Event::Started { id, info } => {
                    if let Some(item) = self.get_mut(id) {
                        if let Some(name) = info.path.file_name() {
                            item.name = name.to_string_lossy().into_owned();
                        }
                        item.path = Some(info.path);
                        item.mime = info.mime.or(item.mime.take());
                        item.total = info.total;
                        item.resumable = info.resumable;
                        item.validator = info.validator;
                        if item.url.scheme() != "data" {
                            item.url = info.final_url;
                        }
                        println!("downloading {} to {}", item.url, item.name);
                    }
                }
                Event::Finished { id, outcome } => {
                    // A probe that ended before answering (should not happen).
                    if let Some(load) = self.probes.remove(&id) {
                        drop(load);
                    }
                    let Some(item) = self.get_mut(id) else {
                        continue;
                    };
                    item.control = None;
                    item.speed = None;
                    match outcome {
                        Outcome::Done { path, size } => {
                            println!("downloaded {}", path.display());
                            item.name = path
                                .file_name()
                                .map(|n| n.to_string_lossy().into_owned())
                                .unwrap_or_default();
                            item.path = Some(path);
                            item.received = size;
                            item.total = Some(size);
                            item.state = State::Done;
                            item.bytes = None;
                        }
                        Outcome::Paused { received } => {
                            item.received = received;
                            item.state = State::Paused;
                        }
                        Outcome::Cancelled => {
                            item.received = 0;
                            item.state = State::Cancelled;
                        }
                        Outcome::Failed(reason) => {
                            eprintln!("download failed: {reason}");
                            // What arrived stays for Resume only when the server can
                            // send the rest.
                            item.received = item
                                .control
                                .as_ref()
                                .map_or(item.received, |c| c.received.load(Ordering::Relaxed));
                            if !item.resumable
                                && let Some(path) = &item.path
                            {
                                let _ = std::fs::remove_file(names::part_path(path));
                            }
                            item.state = State::Failed(reason);
                        }
                    }
                }
            }
            self.save.changed();
        }
        changed
    }

    pub fn pause(&mut self, id: u64) {
        if let Some(control) = self
            .items
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.control.as_ref())
        {
            control.pause();
        }
    }

    pub fn cancel(&mut self, id: u64) {
        let Some(item) = self.get_mut(id) else { return };
        match &item.control {
            Some(control) => control.cancel(),
            None => {
                // Paused: nothing is running, so delete what arrived here.
                if let Some(path) = &item.path {
                    let _ = std::fs::remove_file(names::part_path(path));
                }
                item.state = State::Cancelled;
                item.received = 0;
                self.save.changed();
            }
        }
    }

    /// Resume a paused download, or try a failed or cancelled one again.
    pub fn resume(&mut self, id: u64) {
        let Some(item) = self.get_mut(id) else { return };
        if !matches!(item.state, State::Paused) {
            // Start over under the same name if nobody took it meanwhile.
            if let Some(path) = &item.path {
                let _ = std::fs::remove_file(names::part_path(path));
            }
            item.path = None;
            item.state = State::Running;
        } else if !item.resumable {
            item.state = State::Running;
        }
        self.start(id, None, false);
    }

    /// Take a download off the list (the file stays).
    pub fn remove(&mut self, id: u64) {
        self.cancel_if_running(id);
        self.items.retain(|i| i.id != id);
        self.save.changed();
    }

    fn cancel_if_running(&mut self, id: u64) {
        if let Some(control) = self
            .items
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.control.as_ref())
        {
            control.cancel();
        }
    }

    /// Take finished, failed and cancelled downloads off the list (the files stay).
    pub fn clear_finished(&mut self) {
        self.items
            .retain(|i| matches!(i.state, State::Running | State::Paused | State::Checking));
        self.save.changed();
    }

    /// Write the list if it changed and the time has come (`None`: write now).
    pub fn save(&mut self, now: Option<Instant>) {
        let due = match (self.save.due(), now) {
            (None, _) => return,
            (Some(due), Some(now)) => now >= due,
            (Some(_), None) => true,
        };
        if !due {
            return;
        }
        let list: Vec<&Item> = self
            .items
            .iter()
            .filter(|i| i.state != State::Checking)
            .collect();
        if let Err(err) = store::write_json(&self.list_path, &list) {
            eprintln!("downloads: {err}");
        }
        self.save.done();
    }

    pub fn save_due(&self) -> Option<Instant> {
        self.save.due()
    }

    /// Pause every running download (when the browser closes), so it can be resumed next
    /// time where the server allows it.
    pub fn shutdown(&mut self) {
        for item in &mut self.items {
            if let Some(control) = &item.control {
                control.pause();
                item.received = control.received.load(Ordering::Relaxed);
                item.state = if item.resumable {
                    State::Paused
                } else {
                    State::Failed("the browser was closed".to_owned())
                };
            }
        }
        // Answer held tab loads so Servo isn't left waiting.
        self.probes.clear();
        self.save.changed();
        self.save(None);
    }
}

/// Open a finished file with its usual app. Never called without the person clicking.
pub fn open(path: &Path) -> Result<(), String> {
    let mut command = if cfg!(windows) {
        // explorer.exe opens a file with its usual app, like a double-click.
        let mut c = std::process::Command::new("explorer.exe");
        c.arg(path);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg(path);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(path);
        c
    };
    command
        .spawn()
        .map(drop)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))
}

/// Show a file in the system's file manager, selected where that is possible.
pub fn show_in_folder(path: &Path) -> Result<(), String> {
    let mut command = if cfg!(windows) {
        let mut c = std::process::Command::new("explorer.exe");
        let mut arg = std::ffi::OsString::from("/select,");
        arg.push(path);
        c.arg(arg);
        c
    } else if cfg!(target_os = "macos") {
        let mut c = std::process::Command::new("open");
        c.arg("-R").arg(path);
        c
    } else {
        let mut c = std::process::Command::new("xdg-open");
        c.arg(path.parent().unwrap_or(Path::new(".")));
        c
    };
    command
        .spawn()
        .map(drop)
        .map_err(|e| format!("cannot show {}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn which_addresses_are_probed() {
        let yes = [
            "https://example.com/setup.exe",
            "https://example.com/a/b/archive.zip",
            "https://example.com/report.PDF",
            "https://example.com/movie.mkv",
            "https://example.com/photo.heic",
            "https://example.com/thing.weirdext",
            "https://example.com/get?id=3&download=1",
            "https://example.com/get?dl=1",
            "https://bucket.s3.amazonaws.com/x?response-content-disposition=attachment",
        ];
        for url in yes {
            assert!(looks_like_file(&Url::parse(url).unwrap()), "{url}");
        }
        let no = [
            "https://example.com/",
            "https://example.com/about",
            "https://example.com/index.html",
            "https://example.com/page.php?id=1",
            "https://example.com/picture.png",
            "https://example.com/notes.txt",
            "https://example.com/data.json",
            "https://example.com/v1.2",
            "https://example.com/get?dl=0",
        ];
        for url in no {
            assert!(!looks_like_file(&Url::parse(url).unwrap()), "{url}");
        }
    }

    #[test]
    fn page_messages() {
        let page = Url::parse("https://example.com/dir/page").unwrap();
        let mut messages = PageMessages::default();
        let mut out = Vec::new();
        assert!(!messages.read("hello", Some(&page), &mut out));
        let link = format!("{MARK}link {{\"url\":\"files/a.csv\",\"name\":\"report.csv\"}}");
        assert!(messages.read(&link, Some(&page), &mut out));
        let Some(Request::Save { url, name, .. }) = out.pop() else {
            panic!("no save request");
        };
        assert_eq!(url.as_str(), "https://example.com/dir/files/a.csv");
        assert_eq!(name.as_deref(), Some("report.csv"));

        messages.read(
            &format!("{MARK}start {{\"id\":\"b1\",\"name\":\"x.txt\",\"type\":\"text/plain\"}}"),
            Some(&page),
            &mut out,
        );
        messages.read(&format!("{MARK}chunk b1 aGVsbG8g"), Some(&page), &mut out);
        messages.read(&format!("{MARK}chunk b1 d29ybGQ="), Some(&page), &mut out);
        assert!(out.is_empty());
        messages.read(&format!("{MARK}end b1"), Some(&page), &mut out);
        let Some(Request::Bytes { bytes, name, .. }) = out.pop() else {
            panic!("no bytes request");
        };
        assert_eq!(bytes, b"hello world");
        assert_eq!(name.as_deref(), Some("x.txt"));
    }

    #[test]
    fn sizes() {
        assert_eq!(size_text(512), "512 bytes");
        assert_eq!(size_text(1536), "1.5 KB");
        assert_eq!(size_text(5 * 1024 * 1024 * 1024), "5.00 GB");
    }

    #[test]
    fn list_round_trip() {
        let item = Item {
            id: 1,
            url: Url::parse("https://example.com/a.zip").unwrap(),
            referrer: None,
            name: "a.zip".to_owned(),
            path: Some(PathBuf::from("/tmp/a.zip")),
            mime: Some("application/zip".to_owned()),
            state: State::Failed("boom".to_owned()),
            total: Some(10),
            received: 5,
            started: 1,
            resumable: true,
            validator: Some("\"abc\"".to_owned()),
            suggested_name: None,
            control: None,
            speed: None,
            bytes: None,
        };
        let text = serde_json::to_string(&item).unwrap();
        assert!(text.contains("\"state\":\"failed\""), "{text}");
        let back: Item = serde_json::from_str(&text).unwrap();
        assert_eq!(back.state, State::Failed("boom".to_owned()));
        assert_eq!(back.received, 5);
    }
}

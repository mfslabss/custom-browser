//! Things a page asks the browser to draw for it: the list of a dropdown (`<select>`), and
//! the small page dialogs (`alert`, `confirm`, `prompt`, and the "leave this page?" box a
//! page can ask for before you navigate away).
//!
//! Servo hands each one over through [`servo::WebViewDelegate`]. The delegate only
//! collects them ([`Incoming`]); [`Popups`] decides what to show, keeps the page waiting
//! until the person answers, and sends the answer back. The page's script is paused while
//! a dialog is open, but the browser itself never waits: everything is drawn by egui as
//! part of the normal frame (see [`ui`]).
//!
//! Pages can abuse dialogs (an endless loop of `alert`s), so [`Popups`] counts them per tab
//! and site: from the second dialog on, the box offers "Don't let this page show more
//! pop-ups", and a site that opens too many in a short time is blocked on its own. Blocked
//! dialogs are answered as if the person pressed Cancel.
//!
//! What is shown is switchable in [`PageSettings`] (`settings/pages.json`, and the Limits
//! panel), together with Servo's experimental web features.

pub mod ui;

pub mod files;
use std::collections::{HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use servo::{
    AllowOrDenyRequest, ContextMenu, EmbedderControl, EmbedderControlId, SelectElement,
    SimpleDialog, WebViewId,
};
use url::Url;

/// The settings in `settings/pages.json`, also changed from the Limits panel. Every field
/// may be left out of the file, and then takes the default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct PageSettings {
    /// Open the list of a dropdown (`<select>`) when it is clicked. Off: clicking a
    /// dropdown does nothing, as before.
    pub dropdowns: bool,
    /// Show the page's `alert`, `confirm` and `prompt` boxes and the "leave this page?"
    /// box. Off: they are never shown and answered Cancel (leaving is always allowed).
    pub dialogs: bool,
    /// Switch on web features Servo calls experimental (see [`EXPERIMENTAL`]). Some sites
    /// work better with them; a few pages may break or crash a tab.
    pub experimental: bool,
}

impl Default for PageSettings {
    fn default() -> Self {
        Self {
            dropdowns: true,
            dialogs: true,
            experimental: false,
        }
    }
}

/// Servo's experimental features this switch turns on, with what each does in plain words.
/// All of them are off in Servo 0.9 unless switched on.
pub const EXPERIMENTAL: &[(&str, &str)] = &[
    (
        "IntersectionObserver",
        "lazy-loading pictures and endless scrolling",
    ),
    ("IndexedDB", "offline storage used by web apps like webmail"),
    ("FontFace", "fonts loaded by scripts"),
    ("Web Animations", "animations started by scripts"),
    ("Constructed stylesheets", "styles made by scripts"),
    ("Container queries", "layouts that adapt to their box"),
    ("CSS columns", "text in newspaper-style columns"),
    ("execCommand", "bold/italic buttons in some text editors"),
];

impl PageSettings {
    /// Put the experimental switch into Servo's preferences: every feature in
    /// [`EXPERIMENTAL`] on, or back to Servo's own default.
    pub fn apply_to(&self, prefs: &mut servo::Preferences) {
        let default = servo::Preferences::default();
        let pick = |default: bool| self.experimental || default;
        prefs.dom_intersection_observer_enabled = pick(default.dom_intersection_observer_enabled);
        prefs.dom_indexeddb_enabled = pick(default.dom_indexeddb_enabled);
        prefs.dom_fontface_enabled = pick(default.dom_fontface_enabled);
        prefs.dom_web_animations_enabled = pick(default.dom_web_animations_enabled);
        prefs.dom_adoptedstylesheet_enabled = pick(default.dom_adoptedstylesheet_enabled);
        prefs.layout_css_container_queries_enabled =
            pick(default.layout_css_container_queries_enabled);
        prefs.layout_css_columns_enabled = pick(default.layout_css_columns_enabled);
        prefs.dom_exec_command_enabled = pick(default.dom_exec_command_enabled);
    }
}

/// Environment variable that points at a different settings file.
pub const PATH_ENV: &str = "CUSTOM_BROWSER_PAGES";
/// Where the settings are looked for when [`PATH_ENV`] is not set.
pub const DEFAULT_PATH: &str = "settings/pages.json";

pub fn settings_path() -> PathBuf {
    std::env::var_os(PATH_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from(DEFAULT_PATH))
}

/// The settings from the file if it is there and valid, otherwise the defaults. The second
/// value says what was wrong with the file.
pub fn load(path: &Path) -> (PageSettings, Option<String>) {
    let Ok(text) = std::fs::read_to_string(path) else {
        return (PageSettings::default(), None);
    };
    match serde_json::from_str(&text) {
        Ok(settings) => (settings, None),
        Err(err) => (
            PageSettings::default(),
            Some(format!(
                "{} is not valid, using the defaults: {err}",
                path.display()
            )),
        ),
    }
}

pub fn save(path: &Path, settings: &PageSettings) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot save {}: {e}", path.display());
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(fail)?;
    }
    let mut text = serde_json::to_string_pretty(settings).map_err(|e| e.to_string())?;
    text.push('\n');
    std::fs::write(path, text).map_err(fail)
}

/// Something a page asked for, as the delegate collected it.
pub enum Incoming {
    /// A control (dropdown, dialog...) from the page in this tab, which had this address.
    Show(WebViewId, Option<Url>, Box<EmbedderControl>),
    /// The page wants to ask "leave this page?" before navigating away.
    Leave(WebViewId, Option<Url>, AllowOrDenyRequest),
    /// Servo no longer needs this control (the page moved on).
    Hide(EmbedderControlId),
}

/// More dialogs than this from one site in [`BURST_WINDOW`] blocks the site.
const BURST_LIMIT: usize = 5;
const BURST_WINDOW: Duration = Duration::from_secs(10);

/// What is being shown, or waiting to be shown, for one tab.
pub(crate) enum Kind {
    Dropdown {
        control: SelectElement,
        /// Selection as the person is changing it (several pickable at once).
        picked: Vec<usize>,
    },
    Dialog {
        dialog: SimpleDialog,
        /// The text in a prompt's box.
        text: String,
    },
    Leave(AllowOrDenyRequest),
    /// The right-click menu of a page. `at` is where it opens, in points, fixed on the
    /// first frame it is drawn.
    Menu {
        menu: Box<ContextMenu>,
        at: Option<egui::Pos2>,
    },
}

pub(crate) struct Item {
    pub(crate) tab: WebViewId,
    pub(crate) id: Option<EmbedderControlId>,
    /// The site to name in the box ("example.com says"), so it is never mistaken for the
    /// browser's own question.
    pub(crate) site: String,
    pub(crate) kind: Kind,
    /// Offer "Don't let this page show more pop-ups" (it blocks the page's whole site).
    pub(crate) offer_block: bool,
    /// The person ticked that box.
    pub(crate) block_ticked: bool,
    /// The box has been drawn once (to give the prompt's text box the keyboard once).
    pub(crate) shown: bool,
    /// When Servo asked for it.
    born: Instant,
}

/// Dialog counts for one tab, for as long as it stays on one site.
struct Guard {
    site: String,
    recent: VecDeque<Instant>,
    /// Dialogs shown so far on this site in this tab.
    count: u32,
    blocked: bool,
}

/// The dropdowns and dialogs of all tabs, and the settings that switch them.
pub struct Popups {
    pub settings: PageSettings,
    pub path: PathBuf,
    /// What happened at the last save, for the panel.
    pub last_save: Option<Result<(), String>>,
    pub(crate) items: Vec<Item>,
    guards: HashMap<WebViewId, Guard>,
    /// A click to repeat on a dropdown Servo closed again straight away (see
    /// [`Popups::receive`]): the tab and the middle of the dropdown, in device pixels
    /// from the page's top-left corner.
    reopen: Option<(WebViewId, (f32, f32))>,
    last_reopen: Option<Instant>,
    /// File windows that are open: the page's picker and the answer to wait for.
    pickers: Vec<OpenPicker>,
    /// Called from the helper thread when a file window closes, to wake the browser.
    pub file_wake: Option<std::sync::Arc<dyn Fn() + Send + Sync>>,
}

/// A file window that is open: the tab, the page's picker and the answer to wait for.
type OpenPicker = (
    WebViewId,
    servo::FilePicker,
    std::sync::mpsc::Receiver<Option<Vec<PathBuf>>>,
);

/// What a page without a host (a file, a data: URL) is called in the boxes.
pub(crate) const THIS_PAGE: &str = "This page";

/// The name to show for a page's site: its host, or [`THIS_PAGE`] for files and the like.
fn site_of(url: Option<&Url>) -> String {
    url.and_then(|u| u.host_str().map(str::to_owned))
        .filter(|h| !h.is_empty())
        .unwrap_or_else(|| THIS_PAGE.to_owned())
}

/// What a tab's guard is keyed on: the page's origin (scheme, host and port).
fn origin_of(url: Option<&Url>) -> String {
    match url {
        Some(u) if u.origin().is_tuple() => u.origin().ascii_serialization(),
        Some(u) => u.scheme().to_owned(),
        None => String::new(),
    }
}

impl Guard {
    fn new(site: String) -> Self {
        Self {
            site,
            recent: VecDeque::new(),
            count: 0,
            blocked: false,
        }
    }

    /// Count a dialog from `site` at `now`. `None`: the site is blocked. Otherwise whether
    /// to offer blocking it.
    fn count(&mut self, site: String, now: Instant) -> Option<bool> {
        if self.site != site {
            // A new site in this tab starts with a clean slate.
            *self = Guard::new(site);
        }
        if self.blocked {
            return None;
        }
        while self
            .recent
            .front()
            .is_some_and(|t| now.duration_since(*t) > BURST_WINDOW)
        {
            self.recent.pop_front();
        }
        self.recent.push_back(now);
        if self.recent.len() > BURST_LIMIT {
            println!("pages: too many pop-ups from {}, blocking it", self.site);
            self.blocked = true;
            return None;
        }
        self.count += 1;
        Some(self.count > 1)
    }
}

impl Popups {
    pub fn new(settings: PageSettings, path: PathBuf) -> Self {
        Self {
            settings,
            path,
            last_save: None,
            items: Vec::new(),
            guards: HashMap::new(),
            reopen: None,
            last_reopen: None,
            pickers: Vec::new(),
            file_wake: None,
        }
    }

    /// Save the settings to the file now.
    pub fn save(&mut self) {
        let result = save(&self.path, &self.settings);
        match &result {
            Ok(()) => println!("pages: saved {}", self.path.display()),
            Err(err) => eprintln!("pages: {err}"),
        }
        self.last_save = Some(result);
    }

    /// Hand finished file windows' answers to their pages.
    pub fn poll_files(&mut self) {
        let mut i = 0;
        while i < self.pickers.len() {
            match self.pickers[i].2.try_recv() {
                Err(std::sync::mpsc::TryRecvError::Empty) => i += 1,
                answer => {
                    let (_, mut picker, _) = self.pickers.remove(i);
                    match answer {
                        Ok(Some(paths)) => {
                            picker.select(&paths);
                            picker.submit();
                        }
                        _ => picker.dismiss(),
                    }
                }
            }
        }
    }

    /// Take in what pages asked for. Anything switched off or blocked is dropped here,
    /// which gives the page Servo's default answer (Cancel, or "leave").
    pub fn receive(&mut self, incoming: Vec<Incoming>) {
        let now = Instant::now();
        for event in incoming {
            match event {
                Incoming::Hide(id) => {
                    // Servo opens a dropdown on mouse-down, then closes it again when the
                    // select takes the keyboard focus, which only happens on the first
                    // click. If that happens at once, repeat the click: the select has the
                    // focus by then, so the second try stays open.
                    if let Some(item) = self.items.iter().find(|i| i.id == Some(id))
                        && let Kind::Dropdown { control, .. } = &item.kind
                        && now.duration_since(item.born) < Duration::from_millis(300)
                        && self
                            .last_reopen
                            .is_none_or(|t| now.duration_since(t) > Duration::from_secs(1))
                    {
                        let at = control.position();
                        self.reopen = Some((
                            item.tab,
                            (
                                (at.min.x + at.max.x) as f32 / 2.0,
                                (at.min.y + at.max.y) as f32 / 2.0,
                            ),
                        ));
                        self.last_reopen = Some(now);
                    }
                    self.items.retain(|item| item.id != Some(id));
                }
                Incoming::Show(tab, url, control) => {
                    let id = Some(control.id());
                    let kind = match *control {
                        EmbedderControl::SelectElement(control) if self.settings.dropdowns => {
                            // A new dropdown replaces any other open in the same tab.
                            self.items.retain(|i| {
                                !(i.tab == tab && matches!(i.kind, Kind::Dropdown { .. }))
                            });
                            let picked = control.selected_options();
                            Kind::Dropdown { control, picked }
                        }
                        EmbedderControl::SimpleDialog(dialog) if self.settings.dialogs => {
                            let text = match &dialog {
                                SimpleDialog::Prompt(prompt) => prompt.current_value().to_owned(),
                                _ => String::new(),
                            };
                            Kind::Dialog { dialog, text }
                        }
                        EmbedderControl::ContextMenu(menu) => {
                            // A new menu replaces any other open in the same tab.
                            self.items
                                .retain(|i| !(i.tab == tab && matches!(i.kind, Kind::Menu { .. })));
                            Kind::Menu {
                                menu: Box::new(menu),
                                at: None,
                            }
                        }
                        EmbedderControl::FilePicker(picker) => {
                            // One window per tab; a second click while it is open gets "cancel".
                            if !self.pickers.iter().any(|(t, ..)| *t == tab) {
                                let request = files::Request::new(
                                    &picker
                                        .filter_patterns()
                                        .iter()
                                        .map(|p| p.0.clone())
                                        .collect::<Vec<_>>(),
                                    picker.allow_select_multiple(),
                                    picker.select_directory(),
                                );
                                let wake = self.file_wake.clone();
                                let rx = files::pick(request, move || {
                                    if let Some(w) = &wake {
                                        w();
                                    }
                                });
                                self.pickers.push((tab, picker, rx));
                            }
                            continue;
                        }
                        // Everything else (and anything switched off) gets Servo's default
                        // answer when dropped.
                        _ => continue,
                    };
                    let offer_block = match kind {
                        Kind::Dropdown { .. } | Kind::Menu { .. } => false,
                        _ => match self.count_dialog(tab, url.as_ref(), now) {
                            Some(offer) => offer,
                            None => continue,
                        },
                    };
                    self.items.push(Item {
                        tab,
                        id,
                        site: site_of(url.as_ref()),
                        kind,
                        offer_block,
                        block_ticked: false,
                        shown: false,
                        born: now,
                    });
                }
                Incoming::Leave(tab, url, request) => {
                    if !self.settings.dialogs {
                        continue;
                    }
                    let Some(offer_block) = self.count_dialog(tab, url.as_ref(), now) else {
                        continue;
                    };
                    self.items.push(Item {
                        tab,
                        id: None,
                        site: site_of(url.as_ref()),
                        kind: Kind::Leave(request),
                        offer_block,
                        block_ticked: false,
                        shown: false,
                        born: now,
                    });
                }
            }
        }
    }

    /// Count a dialog from the page in `tab`. `None`: the site is blocked, so drop it.
    /// Otherwise whether to offer blocking the site.
    fn count_dialog(&mut self, tab: WebViewId, url: Option<&Url>, now: Instant) -> Option<bool> {
        let site = origin_of(url);
        let guard = self
            .guards
            .entry(tab)
            .or_insert_with(|| Guard::new(site.clone()));
        guard.count(site, now)
    }

    /// Stop showing dialogs from the site open in `tab`, and answer those waiting.
    pub(crate) fn block(&mut self, tab: WebViewId) {
        if let Some(guard) = self.guards.get_mut(&tab) {
            guard.blocked = true;
        }
        self.items.retain(|i| {
            i.tab != tab || matches!(i.kind, Kind::Dropdown { .. } | Kind::Menu { .. })
        });
    }

    /// The site whose dialogs are blocked in `tab`, if any, for the "blocked" note.
    pub(crate) fn blocked_site(&self, tab: WebViewId, url: Option<&Url>) -> Option<String> {
        let guard = self.guards.get(&tab)?;
        (guard.blocked && guard.site == origin_of(url)).then(|| site_of(url))
    }

    /// Let the site in `tab` show dialogs again.
    pub(crate) fn unblock(&mut self, tab: WebViewId) {
        if let Some(guard) = self.guards.get_mut(&tab) {
            guard.blocked = false;
            guard.recent.clear();
        }
    }

    /// Forget everything about tabs that closed or went to sleep. Dropping their items
    /// answers them.
    pub fn retain_tabs(&mut self, awake: &[WebViewId]) {
        self.items.retain(|i| awake.contains(&i.tab));
        self.guards.retain(|tab, _| awake.contains(tab));
    }

    /// A click to send to the page again, if a dropdown needs reopening: the tab and the
    /// spot in device pixels from the page's top-left corner.
    pub fn take_reopen(&mut self) -> Option<(WebViewId, (f32, f32))> {
        self.reopen.take()
    }

    /// Whether something is open over the page in `tab`, so the page should not get the
    /// mouse and keyboard.
    pub fn covers_page(&self, tab: WebViewId) -> bool {
        self.items.iter().any(|i| i.tab == tab) || self.pickers.iter().any(|(t, ..)| *t == tab)
    }

    /// The first thing waiting to be shown for `tab`.
    pub(crate) fn current(&mut self, tab: WebViewId) -> Option<usize> {
        self.items.iter().position(|i| i.tab == tab)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEFAULT_FILE: &str = include_str!("../../settings/pages.json");

    #[test]
    fn default_file_matches_defaults() {
        let file: PageSettings = serde_json::from_str(DEFAULT_FILE).unwrap();
        assert_eq!(file, PageSettings::default());
    }

    #[test]
    fn missing_fields_take_defaults() {
        let s: PageSettings = serde_json::from_str(r#"{"dialogs": false}"#).unwrap();
        assert!(!s.dialogs);
        assert!(s.dropdowns);
        assert!(!s.experimental);
        assert!(serde_json::from_str::<PageSettings>(r#"{"popups": true}"#).is_err());
    }

    #[test]
    fn experimental_switch_sets_and_resets_prefs() {
        let mut prefs = servo::Preferences::default();
        let on = PageSettings {
            experimental: true,
            ..PageSettings::default()
        };
        on.apply_to(&mut prefs);
        assert!(prefs.dom_intersection_observer_enabled);
        assert!(prefs.dom_indexeddb_enabled);
        PageSettings::default().apply_to(&mut prefs);
        let default = servo::Preferences::default();
        assert_eq!(
            prefs.dom_intersection_observer_enabled,
            default.dom_intersection_observer_enabled
        );
        assert_eq!(prefs.dom_indexeddb_enabled, default.dom_indexeddb_enabled);
    }

    #[test]
    fn guard_offers_then_blocks_bursts() {
        let start = Instant::now();
        let site = || "https://spam.example".to_owned();
        let mut guard = Guard::new(site());
        // The first dialog has no "block" box, later ones do.
        assert_eq!(guard.count(site(), start), Some(false));
        for _ in 1..BURST_LIMIT {
            assert_eq!(guard.count(site(), start), Some(true));
        }
        // One more inside the window blocks the site, and it stays blocked.
        assert_eq!(guard.count(site(), start), None);
        assert_eq!(guard.count(site(), start + BURST_WINDOW * 2), None);
        // Another site in the same tab starts fresh.
        assert_eq!(guard.count("https://ok.example".into(), start), Some(false));
    }

    #[test]
    fn guard_forgets_old_dialogs() {
        let start = Instant::now();
        let site = || "https://slow.example".to_owned();
        let mut guard = Guard::new(site());
        for i in 0..20 {
            let at = start + Duration::from_secs(3 * i);
            assert!(guard.count(site(), at).is_some(), "dialog {i} blocked");
        }
    }

    #[test]
    fn site_names() {
        let url = Url::parse("https://example.com:8080/a").unwrap();
        assert_eq!(site_of(Some(&url)), "example.com");
        assert_eq!(origin_of(Some(&url)), "https://example.com:8080");
        let file = Url::parse("file:///tmp/x.html").unwrap();
        assert_eq!(site_of(Some(&file)), "This page");
        assert_eq!(origin_of(Some(&file)), "file");
    }
}

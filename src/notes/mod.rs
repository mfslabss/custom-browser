//! The note-export plugin: send the page you are on (or the text you selected) to a note
//! app. See `docs/note-export.md` for which apps work and how.
//!
//! The list of apps comes from a `notes` plugin pack (data only, installed and turned on in
//! the Plugins panel). The browser itself holds the few ways of sending a note: a Markdown
//! file in a folder, the clipboard, an app link, an email, or a small API call. Nothing
//! runs until you press Export, and nothing keeps running afterwards: reading the page is
//! one script run inside it, and each send is one short-lived thread.

mod http;
mod note;
pub mod secrets;
mod send;
mod targets;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};

use egui::{Button, RichText, TextEdit, Ui};
use serde::{Deserialize, Serialize};
use servo::{JSValue, WebView};

use crate::chrome::Action;
use crate::plugins::{self, Active, Pack};
use crate::theme::Tokens;

pub use note::Note;
pub use send::Screenshot;
pub use targets::NotesPack;
use targets::{Method, Target};

/// Your choices in the Notes panel, kept in `data/notes.json` (your data, ignored by
/// Git). Tokens are never kept here, see [`secrets`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Settings {
    /// Save a picture of the page next to Markdown files.
    screenshot: bool,
    /// Per app: folder, vault name, space ID and so on.
    targets: HashMap<String, send::Fields>,
}

impl Settings {
    fn path() -> PathBuf {
        crate::store::data_dir().join("notes.json")
    }

    fn load() -> Self {
        crate::store::load(&Self::path()).0
    }

    fn save(&self) {
        let text = serde_json::to_string_pretty(self).unwrap_or_default() + "\n";
        if let Err(e) = crate::store::write(&Self::path(), &text) {
            eprintln!("notes: {e}");
        }
    }
}

/// Messages from the page script and send threads back to the panel.
enum Event {
    Captured(Result<Note, String>),
    Sent(Result<send::Outcome, String>),
}

pub struct NotesPanel {
    pub open: bool,
    /// The app list from the `notes` pack that is turned on, if any.
    pack: Option<NotesPack>,
    settings: Settings,
    note: Option<Result<Note, String>>,
    screenshot: Option<Arc<Screenshot>>,
    /// What is happening right now ("Reading the page…", "Sending to Notion…").
    busy: Option<String>,
    message: Option<Result<String, String>>,
    /// Text waiting to go on the clipboard (done while drawing, where egui can reach it).
    copy: Option<String>,
    /// The app whose settings are shown.
    expanded: Option<String>,
    /// Token being typed, per app, and which apps have a saved token.
    token_input: HashMap<String, String>,
    has_token: HashMap<String, bool>,
    tx: Sender<Event>,
    rx: Receiver<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl NotesPanel {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let (tx, rx) = channel();
        let mut panel = Self {
            open: false,
            pack: None,
            settings: Settings::default(),
            note: None,
            screenshot: None,
            busy: None,
            message: None,
            copy: None,
            expanded: None,
            token_input: HashMap::new(),
            has_token: HashMap::new(),
            tx,
            rx,
            wake: Arc::new(wake),
        };
        panel.reload_pack();
        panel
    }

    /// Read which `notes` pack is turned on. Called at start and after a Plugins job.
    pub fn reload_pack(&mut self) {
        self.pack = active_pack(&plugins::plugins_dir());
        if self.pack.is_none() {
            self.open = false;
        }
    }

    /// Whether the Export button shows: a `notes` pack is turned on.
    pub fn enabled(&self) -> bool {
        self.pack.is_some()
    }

    /// Open or close the panel. Returns true if it opened, so the page should be read.
    pub fn toggle(&mut self) -> bool {
        self.open = !self.open && self.enabled();
        if self.open {
            self.settings = Settings::load();
            self.message = None;
            self.has_token.clear();
            if let Some(pack) = &self.pack {
                for t in pack.targets.iter().filter(|t| t.method.needs_token()) {
                    self.has_token
                        .insert(t.id.clone(), secrets::load(&t.id).is_some());
                }
            }
        } else {
            // Let go of the page text and picture.
            self.note = None;
            self.screenshot = None;
            self.token_input.clear();
        }
        self.open
    }

    /// Read the page in `webview`: run the capture script inside it.
    pub fn capture(&mut self, webview: &WebView, screenshot: Option<Screenshot>) {
        self.screenshot = screenshot.map(Arc::new);
        self.note = None;
        self.busy = Some("Reading the page…".to_owned());
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        webview.evaluate_javascript(note::CAPTURE_SCRIPT, move |result| {
            let note = match result {
                Ok(JSValue::String(json)) => Note::from_capture(&json),
                Ok(_) => Err("the page gave back something unexpected".to_owned()),
                Err(e) => Err(format!("could not read this page ({e:?})")),
            };
            let _ = tx.send(Event::Captured(note));
            wake();
        });
    }

    /// Pick up finished work. Returns true if the window should be drawn again.
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(event) = self.rx.try_recv() {
            changed = true;
            self.busy = None;
            match event {
                Event::Captured(note) => self.note = Some(note),
                Event::Sent(Ok(outcome)) => {
                    self.copy = outcome.copy;
                    self.message = Some(Ok(outcome.message));
                }
                Event::Sent(Err(e)) => {
                    eprintln!("notes: {e}");
                    self.message = Some(Err(e));
                }
            }
        }
        changed
    }

    fn start_send(&mut self, target: Target) {
        let Some(Ok(note)) = &self.note else { return };
        let note = note.clone();
        let fields = self
            .settings
            .targets
            .get(&target.id)
            .cloned()
            .unwrap_or_default();
        let shot = (self.settings.screenshot && target.method == Method::Folder)
            .then(|| self.screenshot.clone())
            .flatten();
        let tx = self.tx.clone();
        let wake = self.wake.clone();
        self.busy = Some(format!("Sending to {}…", target.name));
        self.message = None;
        let spawned = std::thread::Builder::new()
            .name("notes-send".to_owned())
            .spawn(move || {
                let result = send::send(&target, &note, &fields, shot.as_deref());
                let _ = tx.send(Event::Sent(result));
                wake();
            });
        if let Err(e) = spawned {
            self.busy = None;
            self.message = Some(Err(format!("cannot start: {e}")));
        }
    }

    /// Draw the panel at the right of the window, if it is open. Returns an action when
    /// the person asks to read the page again.
    pub fn show(&mut self, ui: &mut Ui, t: &Tokens) -> Option<Action> {
        if let Some(text) = self.copy.take() {
            ui.ctx().copy_text(text);
        }
        if !self.open {
            return None;
        }
        let frame = crate::theme::egui_style::banner_frame(t)
            .inner_margin(egui::Margin::same(t.spacing.window_padding as i8));
        egui::Panel::right("notes")
            .frame(frame)
            .default_size(360.0)
            .min_size(280.0)
            .show(ui, |ui| self.contents(ui, t))
            .inner
    }

    fn contents(&mut self, ui: &mut Ui, t: &Tokens) -> Option<Action> {
        let weak = |text: &str| {
            RichText::new(text)
                .color(t.color.text_weak)
                .size(t.font.small)
        };
        let mut action = None;
        ui.horizontal(|ui| {
            ui.label(
                RichText::new("Export to notes")
                    .size(t.font.heading)
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Close").clicked() {
                    action = Some(Action::ToggleNotes);
                }
                if ui
                    .add_enabled(self.busy.is_none(), Button::new("Read again"))
                    .on_hover_text("Read the page again, for example after selecting text")
                    .clicked()
                {
                    action = Some(Action::CaptureNote);
                }
            });
        });
        match &self.note {
            None => {}
            Some(Err(e)) => {
                ui.label(RichText::new(e).color(t.color.error));
            }
            Some(Ok(note)) => {
                ui.label(RichText::new(&note.title).strong());
                let what = if note.selection {
                    "The text you selected"
                } else {
                    "The whole page (select text first to send only that)"
                };
                ui.label(weak(&format!(
                    "{what} · {} characters",
                    note.markdown.len()
                )));
                let preview: String = note.markdown.chars().take(240).collect();
                if !preview.is_empty() {
                    ui.label(weak(&preview.replace('\n', " ")));
                }
            }
        }
        if let Some(busy) = &self.busy {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(busy.as_str());
            });
        } else if let Some(message) = &self.message {
            let (color, text) = match message {
                Ok(text) => (t.color.accent, text),
                Err(text) => (t.color.error, text),
            };
            ui.label(RichText::new(text).color(color));
        }
        let mut settings_changed = false;
        if ui
            .checkbox(
                &mut self.settings.screenshot,
                "Add a screenshot to Markdown files",
            )
            .changed()
        {
            settings_changed = true;
        }
        ui.separator();

        let Some(pack) = self.pack.clone() else {
            return action;
        };
        let ready = self.busy.is_none() && matches!(self.note, Some(Ok(_)));
        let mut send_to = None;
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                for target in pack.targets.iter().filter(|t| t.available()) {
                    egui::Frame::group(ui.style()).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.label(RichText::new(&target.name).strong());
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let label = match target.method {
                                        Method::Clipboard => "Copy",
                                        Method::Folder => "Save",
                                        _ => "Send",
                                    };
                                    if ui.add_enabled(ready, Button::new(label)).clicked() {
                                        send_to = Some(target.clone());
                                    }
                                    let has_settings =
                                        !target.fields().is_empty() || target.method.needs_token();
                                    let open = self.expanded.as_deref() == Some(&target.id);
                                    if has_settings
                                        && ui.add(Button::new("Settings").selected(open)).clicked()
                                    {
                                        self.expanded = (!open).then(|| target.id.clone());
                                    }
                                },
                            );
                        });
                        if !target.help.is_empty() {
                            ui.label(weak(&target.help));
                        }
                        if self.expanded.as_deref() == Some(&target.id) {
                            settings_changed |= self.target_settings(ui, target);
                        }
                    });
                }
            });
        if settings_changed {
            self.settings.save();
        }
        if let Some(target) = send_to {
            self.start_send(target);
        }
        action
    }

    /// The settings of one app. Returns true if a setting changed.
    fn target_settings(&mut self, ui: &mut Ui, target: &Target) -> bool {
        let mut changed = false;
        let fields = self.settings.targets.entry(target.id.clone()).or_default();
        for field in target.fields() {
            ui.label(targets::field_label(&field));
            let value = fields.entry(field.clone()).or_default();
            let hint = match field.as_str() {
                "folder" if cfg!(windows) => r"C:\Users\you\Documents\Notes",
                "folder" => "~/Documents/Notes",
                _ => "",
            };
            changed |= ui
                .add(
                    TextEdit::singleline(value)
                        .hint_text(hint)
                        .desired_width(f32::INFINITY),
                )
                .changed();
        }
        if target.method.needs_token() {
            let saved = self.has_token.get(&target.id).copied().unwrap_or(false);
            ui.label(if saved {
                "Token: saved".to_owned()
            } else {
                "Token: not saved yet".to_owned()
            });
            let input = self.token_input.entry(target.id.clone()).or_default();
            ui.horizontal(|ui| {
                ui.add(
                    TextEdit::singleline(input)
                        .password(true)
                        .hint_text("Paste the token")
                        .desired_width(ui.available_width() - 120.0),
                );
                if ui
                    .add_enabled(!input.trim().is_empty(), Button::new("Save"))
                    .clicked()
                {
                    match secrets::save(&target.id, input) {
                        Ok(place) => {
                            self.message = Some(Ok(format!("Token saved in {place}.")));
                            self.has_token.insert(target.id.clone(), true);
                        }
                        Err(e) => self.message = Some(Err(e)),
                    }
                    input.clear();
                }
                if saved && ui.button("Forget").clicked() {
                    self.message = Some(secrets::delete(&target.id).map(|()| {
                        self.has_token.insert(target.id.clone(), false);
                        "Token deleted.".to_owned()
                    }));
                }
            });
        }
        changed
    }
}

/// The `notes` part of the pack that is turned on, if any.
fn active_pack(dir: &std::path::Path) -> Option<NotesPack> {
    let id = Active::load(dir).notes?;
    let bytes = std::fs::read(dir.join(format!("{id}{}", plugins::EXTENSION))).ok()?;
    let pack = Pack::parse(&bytes).ok()?;
    NotesPack::from_value(pack.notes.as_ref()?).ok()
}

/// The toolbar's Export button, shown only when a `notes` pack is turned on.
pub fn toolbar_button(ui: &mut Ui, t: &Tokens, open: Option<bool>) -> Option<Action> {
    let open = open?;
    let cmd = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    let icon = crate::theme::icons::Icon::Export;
    crate::chrome::icon_button(ui, t, icon, t.size.nav_button, open, true)
        .on_hover_text(format!(
            "Export: send this page or the selected text to a note app ({cmd}+Shift+S)"
        ))
        .clicked()
        .then_some(Action::ToggleNotes)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PACK: &str = include_str!("../../catalog/packs/note-export.plugin.json");

    #[test]
    fn catalog_pack_is_valid() {
        let pack = Pack::parse(PACK.as_bytes()).unwrap();
        let notes = NotesPack::from_value(pack.notes.as_ref().unwrap()).unwrap();
        assert!(notes.targets.len() >= 20);
    }

    #[test]
    fn turned_on_pack_is_found() {
        let dir = std::env::temp_dir().join(format!("cb-notes-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(active_pack(&dir).is_none());
        plugins::install(PACK.as_bytes(), &dir).unwrap();
        assert!(active_pack(&dir).is_none());
        let none = std::path::Path::new("unused");
        plugins::use_pack("note-export", &dir, none, none).unwrap();
        assert!(active_pack(&dir).is_some());
        plugins::remove("note-export", &dir).unwrap();
        assert!(active_pack(&dir).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }
}

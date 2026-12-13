//! The Downloads panel (toolbar button, or Ctrl+J / Cmd+Shift+J on a Mac): the list of
//! downloads with their progress and buttons, the download folder, and a preview of the
//! selected file. Drawn with the theme's tokens like the rest of the chrome.

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, Instant};

use egui::{Button, Color32, RichText, Ui};

use super::preview::{self, Body, Preview};
use super::{Downloads, Item, State, size_text};
use crate::chrome::Action;
use crate::theme::Tokens;

/// What the panel remembers between frames.
#[derive(Default)]
pub struct Panel {
    pub open: bool,
    /// The download whose preview is shown.
    selected: Option<u64>,
    preview: Option<PreviewState>,
    /// A program or script whose Open button was clicked once.
    confirm_open: Option<u64>,
    /// The folder being typed, while changing it.
    folder_draft: Option<String>,
    /// The result of the last Open or Show in folder.
    message: Option<String>,
    /// SHA-256 fingerprint of the selected file: being worked out, or done.
    fingerprint: Option<(u64, Fingerprint)>,
}

enum Fingerprint {
    Working(Receiver<Result<String, String>>),
    Done(Result<String, String>),
}

struct PreviewState {
    id: u64,
    path: PathBuf,
    pending: Option<Receiver<Preview>>,
    ready: Option<Preview>,
    texture: Option<egui::TextureHandle>,
}

impl Panel {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if !self.open {
            // Free the preview's memory while the panel is closed.
            self.preview = None;
            self.confirm_open = None;
        }
    }
}

/// Things clicked in the panel, carried out after drawing.
enum Click {
    Pause(u64),
    Resume(u64),
    Cancel(u64),
    Remove(u64),
    Open(u64),
    Show(u64),
    Select(u64),
    OpenFolder,
    ClearFinished,
    SetFolder(String),
    Fingerprint(u64),
}

/// The toolbar button. Shows how far running downloads are.
pub fn toolbar_button(
    ui: &mut Ui,
    t: &Tokens,
    open: bool,
    progress: Option<(usize, Option<u8>)>,
) -> Option<Action> {
    let key = if cfg!(target_os = "macos") {
        "Cmd+Shift+J"
    } else {
        "Ctrl+J"
    };
    let tip = match progress {
        Some((_, Some(percent))) => format!("Downloads: {percent}% ({key})"),
        Some((count, None)) => format!("Downloads: {count} running ({key})"),
        None => format!("Downloads ({key})"),
    };
    if progress.is_some() {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
    let side = t.size.nav_button;
    let response = crate::chrome::icon_button(
        ui,
        t,
        crate::theme::icons::Icon::Downloads,
        side,
        open,
        true,
    );
    // A thin progress bar along the bottom of the button while something downloads.
    if let Some((_, percent)) = progress {
        let rect = response.rect.shrink2(egui::vec2(6.0, 0.0));
        let bar = egui::Rect::from_min_size(
            egui::pos2(rect.left(), response.rect.bottom() - 4.0),
            egui::vec2(
                rect.width() * f32::from(percent.unwrap_or(100)) / 100.0,
                2.0,
            ),
        );
        ui.painter().rect_filled(bar, 1.0, t.color.progress);
    }
    response
        .on_hover_text(tip)
        .clicked()
        .then_some(Action::ToggleDownloads)
}

/// Draw the panel, if it is open.
pub fn show(downloads: &mut Downloads, ui: &mut Ui, t: &Tokens) {
    if !downloads.panel.open {
        return;
    }
    let frame = crate::theme::egui_style::banner_frame(t)
        .inner_margin(egui::Margin::same(t.spacing.window_padding as i8));
    let mut clicks = Vec::new();
    egui::Panel::right("downloads")
        .frame(frame)
        .default_size(t.size.downloads_panel_width)
        .min_size(260.0)
        .show(ui, |ui| contents(downloads, ui, t, &mut clicks));
    for click in clicks {
        apply(downloads, click);
    }
    if downloads.any_running() {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
}

fn weak(t: &Tokens, text: impl Into<String>) -> RichText {
    RichText::new(text.into())
        .color(Color32::from(t.color.text_weak))
        .size(t.font.small)
}

fn contents(downloads: &mut Downloads, ui: &mut Ui, t: &Tokens, clicks: &mut Vec<Click>) {
    ui.horizontal(|ui| {
        ui.label(RichText::new("Downloads").size(t.font.heading).strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button("Close").clicked() {
                downloads.panel.toggle();
            }
            if ui
                .button("Clear")
                .on_hover_text("Take finished downloads off the list (the files stay)")
                .clicked()
            {
                clicks.push(Click::ClearFinished);
            }
        });
    });
    folder_row(downloads, ui, t, clicks);
    if let Some(message) = &downloads.panel.message {
        ui.colored_label(Color32::from(t.color.error), message);
    }
    ui.separator();

    let has_preview = downloads.panel.selected.is_some_and(|id| {
        downloads
            .items
            .iter()
            .any(|i| i.id == id && i.state == State::Done)
    });
    let list_height = if has_preview {
        (ui.available_height() * 0.4).max(120.0)
    } else {
        ui.available_height()
    };
    let shown = downloads
        .items
        .iter()
        .filter(|i| i.state != State::Checking)
        .count();
    if shown == 0 {
        ui.label(weak(
            t,
            "Files you download show up here. Any kind of file can be downloaded.",
        ));
    }
    egui::ScrollArea::vertical()
        .id_salt("downloads-list")
        .max_height(list_height)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            let selected = downloads.panel.selected;
            let confirm = downloads.panel.confirm_open;
            for item in downloads.items.iter_mut().rev() {
                if item.state == State::Checking {
                    continue;
                }
                row(
                    ui,
                    t,
                    item,
                    selected == Some(item.id),
                    confirm == Some(item.id),
                    clicks,
                );
                ui.add_space(t.spacing.item_y);
            }
        });
    if has_preview {
        ui.separator();
        preview_area(downloads, ui, t, clicks);
    }
}

fn folder_row(downloads: &mut Downloads, ui: &mut Ui, t: &Tokens, clicks: &mut Vec<Click>) {
    let folder = downloads.folder();
    match &mut downloads.panel.folder_draft {
        None => {
            ui.horizontal_wrapped(|ui| {
                ui.label(weak(t, format!("Saving to {}", folder.display())));
                if ui.small_button("Change").clicked() {
                    downloads.panel.folder_draft = Some(downloads.settings.folder.clone());
                }
                if ui.small_button("Open folder").clicked() {
                    clicks.push(Click::OpenFolder);
                }
            });
        }
        Some(draft) => {
            ui.label(weak(
                t,
                "Folder to save downloads in (leave empty for your Downloads folder):",
            ));
            let edit = ui.add(
                egui::TextEdit::singleline(draft)
                    .hint_text(super::settings::system_downloads().display().to_string())
                    .desired_width(f32::INFINITY),
            );
            let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            let typed = draft.clone();
            let mut cancel = false;
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() || enter {
                    clicks.push(Click::SetFolder(typed));
                }
                if ui.button("Use Downloads folder").clicked() {
                    clicks.push(Click::SetFolder(String::new()));
                }
                cancel = ui.button("Cancel").clicked();
            });
            if cancel {
                downloads.panel.folder_draft = None;
            }
        }
    }
    if let Some(err) = &downloads.settings_error {
        ui.colored_label(Color32::from(t.color.error), err);
    }
}

/// The short status line of a download.
fn status(item: &mut Item) -> String {
    let received = item.received();
    let total = item.total();
    match &item.state {
        State::Running => {
            let now = Instant::now();
            // Speed, smoothed, updated at most twice a second.
            let speed = match item.speed {
                Some((bytes, at, speed)) if now.duration_since(at) < Duration::from_millis(500) => {
                    let _ = bytes;
                    speed
                }
                Some((bytes, at, speed)) => {
                    let seconds = now.duration_since(at).as_secs_f64();
                    let current = received.saturating_sub(bytes) as f64 / seconds;
                    let smoothed = if speed > 0.0 {
                        speed * 0.6 + current * 0.4
                    } else {
                        current
                    };
                    item.speed = Some((received, now, smoothed));
                    smoothed
                }
                None => {
                    item.speed = Some((received, now, 0.0));
                    0.0
                }
            };
            let mut text = match total {
                Some(total) => format!("{} of {}", size_text(received), size_text(total)),
                None => size_text(received),
            };
            if speed > 1.0 {
                text.push_str(&format!(" · {}/s", size_text(speed as u64)));
                if let Some(total) = total {
                    let left = total.saturating_sub(received) as f64 / speed;
                    text.push_str(&format!(" · {} left", duration_text(left as u64)));
                }
            }
            text
        }
        State::Checking => "Checking…".to_owned(),
        State::Paused => match total {
            Some(total) => format!("Paused · {} of {}", size_text(received), size_text(total)),
            None => format!("Paused · {}", size_text(received)),
        },
        State::Done => format!("{} · {}", size_text(total.unwrap_or(received)), item.site()),
        State::Failed(reason) => format!("Failed: {reason}"),
        State::Cancelled => "Cancelled".to_owned(),
    }
}

fn duration_text(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds} s"),
        60..3600 => format!("{} min", seconds.div_ceil(60)),
        _ => format!("{} h {} min", seconds / 3600, seconds / 60 % 60),
    }
}

fn row(
    ui: &mut Ui,
    t: &Tokens,
    item: &mut Item,
    selected: bool,
    confirming: bool,
    clicks: &mut Vec<Click>,
) {
    let fill = if selected {
        Color32::from(t.color.list_row_hover)
    } else {
        Color32::TRANSPARENT
    };
    let frame = egui::Frame::new()
        .fill(fill)
        .corner_radius(crate::theme::egui_style::radius(t.rounding.list_row))
        .inner_margin(egui::Margin::symmetric(
            t.spacing.list_row_padding_x as i8,
            t.spacing.list_row_padding_y as i8,
        ));
    frame.show(ui, |ui| {
        ui.set_width(ui.available_width());
        let kind = item.kind();
        ui.horizontal(|ui| {
            let label = kind.map_or("File", |k| k.group.label());
            ui.label(weak(t, label));
            ui.add(
                egui::Label::new(RichText::new(&item.name).strong().size(t.font.body)).truncate(),
            )
            .on_hover_text(item.url.as_str());
        });
        let status_text = status(item);
        let failed = matches!(item.state, State::Failed(_));
        let color = if failed {
            Color32::from(t.color.error)
        } else {
            Color32::from(t.color.text_weak)
        };
        ui.add(egui::Label::new(RichText::new(status_text).color(color).size(t.font.small)).wrap());
        if matches!(item.state, State::Running | State::Paused) {
            let fraction = item
                .total()
                .filter(|t| *t > 0)
                .map(|total| item.received() as f32 / total as f32);
            let mut bar = egui::ProgressBar::new(fraction.unwrap_or(0.0))
                .desired_height(6.0)
                .fill(Color32::from(t.color.progress));
            if fraction.is_none() && item.state == State::Running {
                bar = bar.animate(true);
            }
            ui.add(bar);
        }
        if item.risky() && item.state == State::Done {
            ui.add(
                egui::Label::new(
                    RichText::new(format!(
                        "This is a {} and can change your computer. Only open it if you trust {}.",
                        kind.map_or("program", |k| k.group.label()).to_lowercase(),
                        item.site()
                    ))
                    .color(Color32::from(t.color.warning))
                    .size(t.font.small),
                )
                .wrap(),
            );
        }
        ui.horizontal_wrapped(|ui| buttons(ui, item, confirming, clicks));
    });
}

fn buttons(ui: &mut Ui, item: &Item, confirming: bool, clicks: &mut Vec<Click>) {
    let id = item.id;
    match &item.state {
        State::Running => {
            if item.resumable {
                if ui.small_button("Pause").clicked() {
                    clicks.push(Click::Pause(id));
                }
            } else {
                ui.add_enabled(false, Button::new("Pause").small())
                    .on_disabled_hover_text("This server can't continue a download later");
            }
            if ui.small_button("Cancel").clicked() {
                clicks.push(Click::Cancel(id));
            }
        }
        State::Paused => {
            if ui.small_button("Resume").clicked() {
                clicks.push(Click::Resume(id));
            }
            if ui.small_button("Cancel").clicked() {
                clicks.push(Click::Cancel(id));
            }
        }
        State::Done => {
            let exists = item.path.as_ref().is_some_and(|p| p.exists());
            if !exists {
                ui.label("The file was moved or deleted");
                if ui.small_button("Download again").clicked() {
                    clicks.push(Click::Resume(id));
                }
                if ui.small_button("Remove").clicked() {
                    clicks.push(Click::Remove(id));
                }
                return;
            }
            let open_label = if confirming { "Open anyway" } else { "Open" };
            if ui.small_button(open_label).clicked() {
                clicks.push(Click::Open(id));
            }
            if ui.small_button("Show in folder").clicked() {
                clicks.push(Click::Show(id));
            }
            if ui.small_button("Preview").clicked() {
                clicks.push(Click::Select(id));
            }
            if ui
                .small_button("Remove")
                .on_hover_text("Take it off the list (the file stays)")
                .clicked()
            {
                clicks.push(Click::Remove(id));
            }
        }
        State::Failed(_) | State::Cancelled => {
            let label = if item.state == State::Cancelled {
                "Download again"
            } else if item.resumable && item.received > 0 {
                "Resume"
            } else {
                "Try again"
            };
            if ui.small_button(label).clicked() {
                clicks.push(Click::Resume(id));
            }
            if ui.small_button("Remove").clicked() {
                clicks.push(Click::Remove(id));
            }
        }
        State::Checking => {}
    }
}

fn preview_area(downloads: &mut Downloads, ui: &mut Ui, t: &Tokens, clicks: &mut Vec<Click>) {
    let Some(id) = downloads.panel.selected else {
        return;
    };
    let Some(item) = downloads.items.iter().find(|i| i.id == id) else {
        return;
    };
    let Some(path) = item.path.clone() else {
        return;
    };
    let mime = item.mime.clone();
    let name = item.name.clone();
    let size = item.total.unwrap_or(item.received);
    let kind = item.kind();
    let site = item.site();
    let panel = &mut downloads.panel;

    // Start making the preview if it is not there yet (or is for another file).
    if panel
        .preview
        .as_ref()
        .is_none_or(|p| p.id != id || p.path != path)
    {
        let (tx, rx) = channel();
        let job_path = path.clone();
        let spawned = std::thread::Builder::new()
            .name("download-preview".to_owned())
            .spawn(move || {
                let _ = tx.send(preview::build(&job_path, mime.as_deref()));
            });
        panel.preview = Some(PreviewState {
            id,
            path: path.clone(),
            pending: spawned.is_ok().then_some(rx),
            ready: None,
            texture: None,
        });
    }
    let state = panel.preview.as_mut().expect("just set");
    if let Some(rx) = &state.pending {
        match rx.try_recv() {
            Ok(preview) => {
                state.ready = Some(preview);
                state.pending = None;
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => state.pending = None,
        }
    }

    ui.horizontal(|ui| {
        ui.label(RichText::new("Preview").strong());
        ui.add(egui::Label::new(weak(t, &name)).truncate());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.small_button("Hide").clicked() {
                panel.selected = None;
                panel.preview = None;
            }
        });
    });
    let Some(state) = panel.preview.as_mut() else {
        return;
    };

    egui::ScrollArea::vertical()
        .id_salt("downloads-preview")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let max_height = t.size.preview_height;
            egui::Grid::new("download-facts")
                .num_columns(2)
                .spacing([t.spacing.item_x * 2.0, t.spacing.item_y])
                .show(ui, |ui| {
                    let mut fact = |label: &str, value: String| {
                        ui.label(weak(t, label));
                        ui.add(egui::Label::new(value).wrap());
                        ui.end_row();
                    };
                    fact(
                        "Type",
                        kind.map_or_else(
                            || "Unknown".to_owned(),
                            |k| format!("{} (.{})", k.group.label(), k.ext),
                        ),
                    );
                    fact("Size", size_text(size));
                    fact("From", site);
                    fact("Saved as", path.display().to_string());
                    if let Some(ready) = &state.ready {
                        for (label, value) in &ready.facts {
                            fact(label, value.clone());
                        }
                    }
                });
            fingerprint_row(&mut panel.fingerprint, id, ui, t, clicks);
            ui.add_space(t.spacing.item_y * 2.0);
            let Some(ready) = &state.ready else {
                if state.pending.is_some() {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Making the preview…");
                    });
                }
                return;
            };
            match &ready.body {
                Body::Image(image) => {
                    let texture = state.texture.get_or_insert_with(|| {
                        ui.ctx().load_texture(
                            "download-preview",
                            image.clone(),
                            egui::TextureOptions::LINEAR,
                        )
                    });
                    let [w, h] = image.resolution();
                    // Never larger than one point per pixel.
                    let scale = (ui.available_width() / w as f32)
                        .min(max_height / h as f32)
                        .min(1.0);
                    let size = egui::vec2(w as f32, h as f32) * scale;
                    ui.add(egui::Image::new((texture.id(), size)));
                }
                Body::Text { text, cut } => {
                    let frame = egui::Frame::new()
                        .fill(Color32::from(t.color.input_background))
                        .corner_radius(crate::theme::egui_style::radius(t.rounding.widget))
                        .inner_margin(egui::Margin::same(t.spacing.menu_padding as i8));
                    frame.show(ui, |ui| {
                        egui::ScrollArea::both()
                            .id_salt("downloads-text")
                            .max_height(max_height)
                            .show(ui, |ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(text.as_str())
                                            .monospace()
                                            .size(t.font.monospace),
                                    )
                                    .extend(),
                                );
                            });
                    });
                    if *cut {
                        ui.label(weak(t, "Only the start of the file is shown."));
                    }
                }
                Body::Zip {
                    entries,
                    more,
                    text,
                } => {
                    if let Some(text) = text {
                        ui.label(RichText::new("Text").strong());
                        egui::ScrollArea::vertical()
                            .id_salt("downloads-doc-text")
                            .max_height(max_height * 0.6)
                            .show(ui, |ui| {
                                ui.add(egui::Label::new(text.as_str()).wrap());
                            });
                        ui.add_space(t.spacing.item_y * 2.0);
                    }
                    ui.label(RichText::new("Contents").strong());
                    egui::ScrollArea::vertical()
                        .id_salt("downloads-zip")
                        .max_height(max_height * 0.6)
                        .show(ui, |ui| {
                            for (name, size) in entries {
                                ui.horizontal(|ui| {
                                    ui.add(
                                        egui::Label::new(
                                            RichText::new(name).monospace().size(t.font.small),
                                        )
                                        .truncate(),
                                    );
                                    if !name.ends_with('/') {
                                        ui.label(weak(t, size_text(*size)));
                                    }
                                });
                            }
                            if *more > 0 {
                                ui.label(weak(t, format!("…and {more} more")));
                            }
                        });
                }
                Body::None(reason) => {
                    ui.label(weak(t, reason));
                }
            }
        });
}

fn fingerprint_row(
    fingerprint: &mut Option<(u64, Fingerprint)>,
    id: u64,
    ui: &mut Ui,
    t: &Tokens,
    clicks: &mut Vec<Click>,
) {
    if let Some((for_id, Fingerprint::Working(rx))) = fingerprint
        && *for_id == id
    {
        match rx.try_recv() {
            Ok(result) => *fingerprint = Some((id, Fingerprint::Done(result))),
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                ui.ctx().request_repaint_after(Duration::from_millis(200));
            }
            Err(_) => *fingerprint = None,
        }
    }
    match fingerprint {
        Some((for_id, Fingerprint::Working(_))) if *for_id == id => {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(weak(t, "Working out the SHA-256 fingerprint…"));
            });
        }
        Some((for_id, Fingerprint::Done(result))) if *for_id == id => match result {
            Ok(hash) => {
                ui.label(weak(t, "SHA-256 (compare with the one the site lists):"));
                ui.add(
                    egui::TextEdit::singleline(&mut hash.as_str())
                        .font(egui::TextStyle::Monospace)
                        .desired_width(f32::INFINITY),
                );
            }
            Err(err) => {
                ui.colored_label(Color32::from(t.color.error), err);
            }
        },
        _ => {
            if ui
                .small_button("SHA-256 fingerprint")
                .on_hover_text("Check the file is exactly what the site published")
                .clicked()
            {
                clicks.push(Click::Fingerprint(id));
            }
        }
    }
}

/// SHA-256 of a file, read in pieces.
fn sha256(path: &std::path::Path) -> Result<String, String> {
    use sha2::Digest;
    use std::io::Read;
    let mut file = std::fs::File::open(path).map_err(|e| format!("cannot read the file: {e}"))?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0; 1024 * 1024];
    loop {
        let n = file
            .read(&mut buffer)
            .map_err(|e| format!("cannot read the file: {e}"))?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hasher
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}

fn apply(downloads: &mut Downloads, click: Click) {
    let path_of = |downloads: &Downloads, id: u64| {
        downloads
            .items
            .iter()
            .find(|i| i.id == id)
            .and_then(|i| i.path.clone())
    };
    downloads.panel.message = None;
    match click {
        Click::Pause(id) => downloads.pause(id),
        Click::Resume(id) => downloads.resume(id),
        Click::Cancel(id) => downloads.cancel(id),
        Click::Remove(id) => {
            if downloads.panel.selected == Some(id) {
                downloads.panel.selected = None;
                downloads.panel.preview = None;
            }
            downloads.remove(id);
        }
        Click::Open(id) => {
            let risky = downloads
                .items
                .iter()
                .find(|i| i.id == id)
                .is_some_and(Item::risky);
            // Programs and scripts need a second click ("Open anyway").
            if risky && downloads.panel.confirm_open != Some(id) {
                downloads.panel.confirm_open = Some(id);
                return;
            }
            downloads.panel.confirm_open = None;
            if let Some(path) = path_of(downloads, id)
                && let Err(err) = super::open(&path)
            {
                downloads.panel.message = Some(err);
            }
        }
        Click::Show(id) => {
            if let Some(path) = path_of(downloads, id)
                && let Err(err) = super::show_in_folder(&path)
            {
                downloads.panel.message = Some(err);
            }
        }
        Click::Select(id) => {
            downloads.panel.selected = if downloads.panel.selected == Some(id) {
                None
            } else {
                Some(id)
            };
        }
        Click::OpenFolder => {
            let folder = downloads.folder();
            let _ = std::fs::create_dir_all(&folder);
            if let Err(err) = super::open(&folder) {
                downloads.panel.message = Some(err);
            }
        }
        Click::ClearFinished => {
            downloads.panel.selected = None;
            downloads.panel.preview = None;
            downloads.clear_finished();
        }
        Click::SetFolder(folder) => {
            downloads.set_folder(&folder);
            downloads.panel.folder_draft = None;
        }
        Click::Fingerprint(id) => {
            if let Some(path) = path_of(downloads, id) {
                let (tx, rx) = channel();
                let started = std::thread::Builder::new()
                    .name("download-fingerprint".to_owned())
                    .spawn(move || {
                        let _ = tx.send(sha256(&path));
                    });
                if started.is_ok() {
                    downloads.panel.fingerprint = Some((id, Fingerprint::Working(rx)));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(duration_text(5), "5 s");
        assert_eq!(duration_text(61), "2 min");
        assert_eq!(duration_text(3700), "1 h 1 min");
    }

    #[test]
    fn fingerprints() {
        let dir = crate::store::tests::temp_dir("sha");
        let path = dir.join("abc.txt");
        std::fs::write(&path, b"abc").unwrap();
        assert_eq!(
            sha256(&path).unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

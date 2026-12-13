//! The app background ("backdrop"): a picture behind the browser's own controls, shown
//! on the new-tab page and through the see-through tab strip and toolbar.
//!
//! Where the picture comes from is set in `settings/backdrop.json` (or the file in the
//! `CUSTOM_BROWSER_BACKDROP` environment variable):
//!
//! ```json
//! { "source": "wallpaper-engine" }
//! { "source": "lively" }
//! { "source": "image", "image": "C:\\Users\\me\\Pictures\\mountains.jpg" }
//! ```
//!
//! `wallpaper-engine` and `lively` use the wallpaper you have picked in those apps (see
//! [`find`]). Backdrop plugin packs write this file; the theme editor changes it too.
//! With no file, or `"source": "none"`, the background is the theme's gradient
//! (`color.backdrop_top` to `color.backdrop_bottom`).
//!
//! It stays light: the picture is found and decoded once, on a short-lived thread, and
//! shrunk to at most [`MAX_SIDE`] pixels. After that it is one texture that egui draws
//! only when the window is redrawn anyway, so a still window still uses no CPU.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};

use serde::{Deserialize, Serialize};

use crate::theme::Tokens;

/// Environment variable that points at a different backdrop settings file.
pub const PATH_ENV: &str = "CUSTOM_BROWSER_BACKDROP";
/// The longest side a backdrop picture is kept at, in pixels. Bigger pictures are shrunk
/// once when they load, which keeps memory use down (a 4K picture would be 33 MB; at 1920 pixels it is 15 MB).
pub const MAX_SIDE: u32 = 1920;
/// The sizes offered in the theme panel, longest side in pixels. 0 means the original size
/// (for a video, up to [`VIDEO_ORIGINAL`]).
pub const SIZES: [u32; 5] = [1280, 1920, 2560, 3840, 0];
/// What "Original" means for a video: its frames are never decoded bigger than this.
#[cfg(feature = "media")]
pub const VIDEO_ORIGINAL: u32 = 3840;

/// The backdrop settings file. Without [`PATH_ENV`] it sits next to the search settings,
/// which makes it `settings/backdrop.json` unless those were moved too.
pub fn settings_path() -> PathBuf {
    crate::plugins::backdrop_path(&crate::search::settings_path())
}

/// Where the backdrop picture comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Source {
    /// No picture: just the theme's gradient.
    #[default]
    None,
    /// A picture file of your own.
    Image,
    /// The wallpaper picked in Wallpaper Engine (Windows, through Steam).
    WallpaperEngine,
    /// The wallpaper picked in Lively Wallpaper (Windows).
    Lively,
}

/// How a picture is sized to the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Fit {
    /// The whole picture shows, centred, over a darker stretched copy of itself that fills
    /// the rest of the window. Nothing is cropped.
    #[default]
    Fit,
    /// The picture fills the window and the parts that stick out are cropped.
    Fill,
}

/// The contents of `settings/backdrop.json`, and the `backdrop` part of a backdrop pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    /// The longest side the picture or video is kept at, in pixels; 0 is the original
    /// size. Bigger looks sharper but uses more memory and (for video) CPU.
    #[serde(skip_serializing_if = "is_default_size")]
    pub max_size: u32,
    pub source: Source,
    /// The picture file, for `"source": "image"`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// For `wallpaper-engine` and `lively`: one particular wallpaper (the path of its
    /// `project.json`, or of its Lively folder). Empty means whatever is picked in the app.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub item: String,
    /// Whole picture (`"fit"`, the default) or cropped to fill (`"fill"`).
    #[serde(skip_serializing_if = "is_default_fit")]
    pub fit: Fit,
}

fn is_default_fit(fit: &Fit) -> bool {
    *fit == Fit::default()
}

fn is_default_size(size: &u32) -> bool {
    *size == MAX_SIDE
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            max_size: MAX_SIDE,
            source: Source::None,
            image: String::new(),
            item: String::new(),
            fit: Fit::default(),
        }
    }
}

impl Settings {
    pub fn parse(text: &str) -> Result<Self, String> {
        let settings: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if settings.source == Source::Image && settings.image.trim().is_empty() {
            return Err("\"source\": \"image\" needs an \"image\" file".to_owned());
        }
        Ok(settings)
    }

    pub fn to_file_text(&self) -> String {
        serde_json::to_string_pretty(self).expect("settings always serialise") + "\n"
    }

    /// The settings in `path`; none if the file is missing. The error says what is wrong.
    pub fn load(path: &Path) -> Result<Self, String> {
        match std::fs::read_to_string(path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(format!("cannot read {}: {e}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<(), String> {
        let fail = |e: std::io::Error| format!("cannot save {}: {e}", path.display());
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).map_err(fail)?;
        }
        std::fs::write(path, self.to_file_text()).map_err(fail)
    }
}

/// What a finished loading job sends back: the picture (none for colours only) and a
/// sentence for the theme editor, or why it failed.
type Loaded = Result<(Option<Picture>, String, Option<PathBuf>), String>;

/// The backdrop as the running browser sees it: its settings, the picture on the GPU, and
/// the loading job, if one is running.
pub struct Backdrop {
    pub settings: Settings,
    path: PathBuf,
    /// What the theme editor says about the backdrop: a note, or what went wrong.
    pub status: Result<String, String>,
    texture: Option<egui::TextureHandle>,
    /// The playing video wallpaper, if there is one (`media` builds only).
    #[cfg(feature = "media")]
    video: Option<crate::backdrop_video::Player>,
    /// The window is hidden or minimised, so a video wallpaper should stay paused.
    paused: bool,
    pending: Option<Receiver<Loaded>>,
    /// The blur the current picture was made with, and the one wanted now.
    loaded_blur: f32,
    wanted_blur: f32,
    /// Load again as soon as the running job ends (settings changed meanwhile).
    again: bool,
    /// Called from the loading thread when it is done, to wake the window.
    wake: Arc<dyn Fn() + Send + Sync>,
}

impl Backdrop {
    pub fn new(wake: impl Fn() + Send + Sync + 'static) -> Self {
        let path = settings_path();
        let (settings, status) = match Settings::load(&path) {
            Ok(s) => (s, Ok(String::new())),
            Err(e) => {
                eprintln!("backdrop: {e}");
                (Settings::default(), Err(e))
            }
        };
        Self {
            settings,
            path,
            status,
            texture: None,
            #[cfg(feature = "media")]
            video: None,
            paused: false,
            pending: None,
            loaded_blur: 0.0,
            wanted_blur: 0.0,
            again: false,
            wake: Arc::new(wake),
        }
    }

    /// A picture is showing.
    pub fn has_picture(&self) -> bool {
        self.texture.is_some() || self.has_video()
    }

    /// Pause the video wallpaper while the window is hidden or minimised, and resume it
    /// when it shows again. Does nothing in a build without the `media` feature.
    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
        #[cfg(feature = "media")]
        if let Some(video) = &self.video {
            video.set_paused(paused);
        }
    }

    /// A video wallpaper is playing.
    fn has_video(&self) -> bool {
        #[cfg(feature = "media")]
        return self.video.is_some();
        #[cfg(not(feature = "media"))]
        false
    }

    /// A picture is being found or decoded.
    pub fn loading(&self) -> bool {
        self.pending.is_some()
    }

    /// Find and decode the picture again, on a short-lived thread.
    pub fn reload(&mut self, blur: f32) {
        self.wanted_blur = blur;
        if self.pending.is_some() {
            self.again = true;
            return;
        }
        self.again = false;
        if self.settings.source == Source::None {
            self.texture = None;
            #[cfg(feature = "media")]
            {
                self.video = None;
            }
            self.status = Ok(String::new());
            return;
        }
        let settings = self.settings.clone();
        let (tx, rx) = channel();
        let wake = self.wake.clone();
        let spawned = std::thread::Builder::new()
            .name("backdrop".to_owned())
            .spawn(move || {
                let loaded = find(&settings).and_then(|found| match found {
                    None => Ok((None, String::new(), None)),
                    Some(found) => decode(&found.image, blur, settings.max_size)
                        .map(|p| (Some(p), found.note, found.video)),
                });
                let _ = tx.send(loaded);
                wake();
            });
        match spawned {
            Ok(_) => {
                self.pending = Some(rx);
                self.loaded_blur = blur;
            }
            Err(e) => self.status = Err(format!("cannot start loading: {e}")),
        }
    }

    /// Change only how the picture is sized; nothing is loaded again.
    pub fn set_fit(&mut self, fit: Fit) {
        self.settings.fit = fit;
        if let Err(e) = self.settings.save(&self.path) {
            eprintln!("backdrop: {e}");
        }
    }

    /// Use new settings (from the theme editor or a dropped picture): save them and load.
    pub fn set(&mut self, settings: Settings, blur: f32) {
        if let Err(e) = settings.save(&self.path) {
            eprintln!("backdrop: {e}");
        }
        self.settings = settings;
        self.reload(blur);
    }

    /// The settings file may have changed (a backdrop pack was turned on or off).
    pub fn check_file(&mut self, blur: f32) {
        if let Ok(settings) = Settings::load(&self.path)
            && settings != self.settings
        {
            self.settings = settings;
            self.reload(blur);
        }
    }

    /// The `backdrop.blur` token may have changed: make the picture again if so.
    pub fn check_blur(&mut self, blur: f32) {
        if self.texture.is_some() && (blur - self.loaded_blur).abs() > 0.05 {
            self.reload(blur);
        }
    }

    /// Pick up a finished job and put its picture on the GPU. Returns true when something
    /// changed, so the window should be redrawn.
    pub fn poll(&mut self, ctx: &egui::Context) -> bool {
        #[cfg(feature = "media")]
        let new_frame = self.video.as_ref().is_some_and(|v| v.has_new_frame());
        #[cfg(not(feature = "media"))]
        let new_frame = false;
        let Some(rx) = &self.pending else {
            return new_frame;
        };
        let Ok(loaded) = rx.try_recv() else {
            return new_frame;
        };
        self.pending = None;
        match loaded {
            Ok((picture, note, _video)) => {
                #[cfg(feature = "media")]
                {
                    // Drop the old video first; start the new one if the wallpaper has one.
                    self.video = None;
                    if let Some(file) = &_video {
                        match crate::backdrop_video::Player::start(
                            file,
                            self.loaded_blur,
                            self.settings.max_size,
                            self.wake.clone(),
                        ) {
                            Ok(player) => {
                                player.set_paused(self.paused);
                                self.video = Some(player);
                            }
                            Err(e) => eprintln!("backdrop video: {e}"),
                        }
                    }
                }
                self.texture = picture.map(|p| {
                    let image = egui::ColorImage::from_rgba_unmultiplied(p.size, &p.rgba);
                    ctx.load_texture("backdrop", image, egui::TextureOptions::LINEAR)
                });
                if !note.is_empty() {
                    println!("backdrop: {note}");
                }
                self.status = Ok(note);
            }
            Err(e) => {
                eprintln!("backdrop: {e}");
                self.texture = None;
                #[cfg(feature = "media")]
                {
                    self.video = None;
                }
                self.status = Err(e);
            }
        }
        if self.again || (self.wanted_blur - self.loaded_blur).abs() > 0.05 {
            self.reload(self.wanted_blur);
        }
        true
    }

    /// Paint the background behind everything: the theme's gradient, then the picture
    /// (filling the window, cropped to keep its shape) with the dimming colour over it.
    pub fn paint(&mut self, ctx: &egui::Context, t: &Tokens) {
        let rect = ctx.content_rect();
        let painter = ctx.layer_painter(egui::LayerId::background());
        let (top, bottom) = (
            egui::Color32::from(t.color.backdrop_top),
            egui::Color32::from(t.color.backdrop_bottom),
        );
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(rect.left_top(), top);
        mesh.colored_vertex(rect.right_top(), top);
        mesh.colored_vertex(rect.right_bottom(), bottom);
        mesh.colored_vertex(rect.left_bottom(), bottom);
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        painter.add(mesh);
        #[cfg(feature = "media")]
        if let Some(video) = &mut self.video
            && let Some(texture) = video.texture(ctx)
        {
            paint_picture(
                &painter,
                texture.id(),
                texture.resolution_vec2(),
                rect,
                self.settings.fit,
            );
            painter.rect_filled(rect, 0.0, egui::Color32::from(t.color.backdrop_dim));
            return;
        }
        if let Some(texture) = &self.texture {
            paint_picture(
                &painter,
                texture.id(),
                texture.resolution_vec2(),
                rect,
                self.settings.fit,
            );
            painter.rect_filled(rect, 0.0, egui::Color32::from(t.color.backdrop_dim));
        }
    }
}

/// Draw a picture into `rect` the way `fit` says. In fit mode the whole picture sits in the
/// middle over a darker stretched copy of itself, so the window is still filled.
fn paint_picture(
    painter: &egui::Painter,
    texture: egui::TextureId,
    picture: egui::Vec2,
    rect: egui::Rect,
    fit: Fit,
) {
    painter.image(
        texture,
        rect,
        cover_uv(picture, rect.size()),
        if fit == Fit::Fit {
            egui::Color32::from_gray(110)
        } else {
            egui::Color32::WHITE
        },
    );
    if fit == Fit::Fit {
        painter.image(
            texture,
            contain_rect(picture, rect),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
    }
}

/// The biggest rectangle with the picture's shape that fits inside `area`, centred.
fn contain_rect(picture: egui::Vec2, area: egui::Rect) -> egui::Rect {
    let scale = (area.width() / picture.x.max(1.0)).min(area.height() / picture.y.max(1.0));
    egui::Rect::from_center_size(area.center(), picture * scale)
}

/// The part of a picture to show so it fills `area` without being squashed: the middle
/// of it, cut down to the area's shape.
fn cover_uv(picture: egui::Vec2, area: egui::Vec2) -> egui::Rect {
    let (pa, aa) = (picture.x / picture.y.max(1.0), area.x / area.y.max(1.0));
    let (w, h) = if pa > aa {
        (aa / pa, 1.0)
    } else {
        (1.0, pa / aa)
    };
    egui::Rect::from_center_size(egui::pos2(0.5, 0.5), egui::vec2(w, h))
}

/// A picture found for the backdrop, and a sentence about it for the theme editor.
#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    pub image: PathBuf,
    pub note: String,
    /// A video file to play over the picture (Wallpaper Engine video wallpapers). Only
    /// played in a build with the `media` feature; otherwise the picture stays.
    pub video: Option<PathBuf>,
}

/// `cargo run -- backdrop check`: print where the background picture is looked for, so a
/// failure can be pasted into a message.
pub fn check_command() -> std::process::ExitCode {
    let mut log = Vec::new();
    let result = wallpaper_engine::find_logged(&mut log);
    println!("Wallpaper Engine lookup:");
    for line in &log {
        println!("  {line}");
    }
    match result {
        Ok(found) => {
            println!("Found: {} ({})", found.image.display(), found.note);
            std::process::ExitCode::SUCCESS
        }
        Err(why) => {
            println!("Not found: {why}");
            std::process::ExitCode::FAILURE
        }
    }
}

/// Find the picture to show for `settings`. `Ok(None)` means no picture (colours only).
pub fn find(settings: &Settings) -> Result<Option<Found>, String> {
    match settings.source {
        Source::None => Ok(None),
        Source::Image => {
            let image = PathBuf::from(settings.image.trim().trim_matches('"'));
            if !image.is_file() {
                return Err(format!("{} was not found", image.display()));
            }
            Ok(Some(Found {
                video: None,
                note: format!("Showing {}", file_name(&image)),
                image,
            }))
        }
        Source::WallpaperEngine if !settings.item.trim().is_empty() => {
            wallpaper_engine::from_project(Path::new(settings.item.trim())).map(Some)
        }
        Source::Lively if !settings.item.trim().is_empty() => {
            lively::from_folder(Path::new(settings.item.trim())).map(Some)
        }
        Source::WallpaperEngine => wallpaper_engine::find().map(Some),
        Source::Lively => lively::find().map(Some),
    }
}

/// One wallpaper an app offers, for the Themes list.
#[derive(Debug, Clone, PartialEq)]
pub struct Wallpaper {
    pub title: String,
    /// "video", "scene", "picture"... as the app names it; empty if unknown.
    pub kind: String,
    /// What goes in [`Settings::item`].
    pub item: String,
}

/// Most wallpapers listed per app, so a huge library cannot make the list heavy.
const MAX_LISTED: usize = 500;

fn list_sorted(mut list: Vec<Wallpaper>) -> Vec<Wallpaper> {
    list.sort_by_key(|w| w.title.to_lowercase());
    list.dedup_by(|a, b| a.item == b.item);
    list.truncate(MAX_LISTED);
    list
}

/// The folders directly inside `dir`.
fn subfolders(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect()
}

/// A decoded picture, ready to become a texture.
pub struct Picture {
    pub size: [usize; 2],
    /// RGBA bytes, not premultiplied.
    pub rgba: Vec<u8>,
}

/// Read and decode a picture file, shrinking it to fit [`MAX_SIDE`]. `blur` (the
/// `backdrop.blur` token) shrinks it further, so the GPU's smooth stretching softens it.
pub fn decode(path: &Path, blur: f32, max_size: u32) -> Result<Picture, String> {
    let image = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?
        .decode()
        .map_err(|e| format!("cannot read the picture {}: {e}", file_name(path)))?;
    let longest = image.width().max(image.height()).max(1);
    let mut target = if max_size == 0 {
        longest
    } else {
        longest.min(max_size)
    };
    if blur > 0.0 {
        // Each point of blur halves the detail a bit more; 64 keeps about 1/33 of it.
        target = ((target as f32) / (1.0 + blur / 2.0)).max(16.0) as u32;
    }
    let image = if target < longest {
        image.thumbnail(target, target)
    } else {
        image
    };
    let rgba = image.into_rgba8();
    Ok(Picture {
        size: [rgba.width() as usize, rgba.height() as usize],
        rgba: rgba.into_raw(),
    })
}

/// Video files the backdrop can play.
fn is_video(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "mp4" | "webm" | "mkv" | "mov" | "m4v" | "avi" | "ogv"
        )
    })
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| path.display().to_string())
}

/// Picture files the backdrop can show (GIFs show their first frame).
fn is_picture(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| {
        matches!(
            e.to_ascii_lowercase().as_str(),
            "jpg" | "jpeg" | "png" | "gif" | "webp" | "bmp"
        )
    })
}

/// Read a small JSON file. Wallpaper apps on Windows sometimes start files with a byte
/// order mark, which JSON readers refuse, so it is skipped.
fn read_json(path: &Path) -> Result<serde_json::Value, String> {
    let text = std::fs::read_to_string(path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .map_err(|e| format!("cannot read {}: {e}", path.display()))
}

/// A string field of a JSON object, looked up without caring about upper or lower case
/// (Lively writes `FileName`, Wallpaper Engine writes `file`).
fn field<'a>(value: &'a serde_json::Value, name: &str) -> Option<&'a str> {
    value
        .as_object()?
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .and_then(|(_, v)| v.as_str())
        .filter(|s| !s.trim().is_empty())
}

/// Wallpaper Engine (a Steam app). Its `config.json` remembers the wallpaper picked for
/// each monitor under `<user>.general.wallpaperconfig.selectedwallpapers.<monitor>.file`.
///
/// `file` is the wallpaper's *main file*, not its `project.json`: for example
/// `C:/Program Files/Steam/steamapps/workshop/content/431960/1552273169/scene.pkg`, or a
/// `.mp4` for a video wallpaper. The `project.json` (title, type, preview picture) sits in
/// the same folder. Paths use forward slashes and can be relative to Wallpaper Engine's
/// own folder for wallpapers that come with it.
pub mod wallpaper_engine {
    use super::*;

    /// Wallpaper Engine's id on Steam; its `appmanifest_<id>.acf` names its folder.
    const APP_ID: &str = "431960";

    pub fn find() -> Result<Found, String> {
        find_logged(&mut Vec::new())
    }

    /// Like [`find`], and writes each step to `log` so `cargo run -- backdrop check` can
    /// show where it looked.
    pub fn find_logged(log: &mut Vec<String>) -> Result<Found, String> {
        let roots = steam_roots();
        log.push(format!(
            "Steam folders checked: {}",
            if roots.is_empty() {
                "none found".to_owned()
            } else {
                roots
                    .iter()
                    .map(|r| r.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ")
            }
        ));
        let libraries = libraries(&roots);
        let engine = engine_folder(&libraries).ok_or_else(|| {
            let looked = if libraries.is_empty() {
                "no Steam folder was found".to_owned()
            } else {
                format!(
                    "looked in {}",
                    libraries
                        .iter()
                        .map(|l| l.display().to_string())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            };
            format!(
                "Wallpaper Engine was not found ({looked}). It must be installed through Steam; \
                 if your Steam games are somewhere unusual, put the folder in the \
                 CUSTOM_BROWSER_STEAM environment variable."
            )
        })?;
        log.push(format!("Wallpaper Engine folder: {}", engine.display()));
        let config_path = engine.join("config.json");
        if !config_path.is_file() {
            return Err(format!(
                "{} does not exist. Open Wallpaper Engine and pick a wallpaper once, then try again.",
                config_path.display()
            ));
        }
        let config = read_json(&config_path)?;
        let Some(file) = selected_file(&config) else {
            let layout = describe_config(&config);
            log.push(format!("config.json layout: {layout}"));
            return Err(format!(
                "{} names no selected wallpaper ({layout}). Choose a wallpaper from the list \
                 on this tab instead.",
                config_path.display()
            ));
        };
        log.push(format!("Selected wallpaper file: {file}"));
        let file = locate(&file, &engine, &libraries).ok_or_else(|| {
            format!("the wallpaper picked in Wallpaper Engine ({file}) was not found on disk")
        })?;
        log.push(format!("Found it at: {}", file.display()));
        from_file(&file)
    }

    /// The main file of the wallpaper on the monitor Wallpaper Engine last used (else the
    /// first monitor). The config looks like this (key names are matched without caring
    /// about upper or lower case, and the user's section name varies):
    ///
    /// ```json
    /// { "famdi": { "wallpaperconfig": { "selectedwallpapers": {
    ///     "Monitor0": { "file": "C:/.../workshop/content/431960/1552273169/scene.pkg",
    ///                   "playlist": { "items": [ ... ] } } } },
    ///   "wallpaperconfigrecent": [ { "config": { "selectedwallpapers": { ... } } } ] } }
    /// ```
    ///
    /// If a monitor has no `file` but plays a playlist, the playlist's first item is used.
    /// If the current selection is empty, the most recent saved one in
    /// `wallpaperconfigrecent` is used.
    pub fn selected_file(config: &serde_json::Value) -> Option<String> {
        fn find_key<'a>(value: &'a serde_json::Value, key: &str) -> Option<&'a serde_json::Value> {
            let map = value.as_object()?;
            map.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case(key))
                .map(|(_, v)| v)
                .or_else(|| map.values().find_map(|v| find_key(v, key)))
        }
        // Every `selectedwallpapers` object anywhere, current ones first (a plain depth
        // first walk visits the current config before the `...recent` list).
        fn all_selected<'a>(value: &'a serde_json::Value, out: &mut Vec<&'a serde_json::Value>) {
            match value {
                serde_json::Value::Object(map) => {
                    for (key, v) in map {
                        if key.eq_ignore_ascii_case("selectedwallpapers") && v.is_object() {
                            out.push(v);
                        } else {
                            all_selected(v, out);
                        }
                    }
                }
                serde_json::Value::Array(items) => items.iter().for_each(|v| all_selected(v, out)),
                _ => {}
            }
        }
        let last = find_key(config, "lastselectedmonitor").and_then(|v| v.as_str());
        let entry_file = |entry: &serde_json::Value| {
            field(entry, "file")
                .map(str::to_owned)
                .or_else(|| {
                    entry
                        .pointer("/playlist/items/0")
                        .and_then(|v| v.as_str())
                        .filter(|s| !s.trim().is_empty())
                        .map(str::to_owned)
                })
                .or_else(|| {
                    // A playlist item can also be an object with a `file`.
                    entry
                        .pointer("/playlist/items/0")
                        .and_then(|v| field(v, "file"))
                        .map(str::to_owned)
                })
        };
        let mut sections = Vec::new();
        all_selected(config, &mut sections);
        sections.into_iter().find_map(|selected| {
            let selected = selected.as_object()?;
            last.and_then(|m| selected.get(m))
                .and_then(entry_file)
                .or_else(|| selected.values().find_map(entry_file))
        })
    }

    /// What `config.json` holds about the selection, for an error message: the top-level
    /// names and, if there is one, what is inside `selectedwallpapers`. Nothing private
    /// is included, only key names.
    pub fn describe_config(config: &serde_json::Value) -> String {
        fn keys(value: &serde_json::Value) -> String {
            match value.as_object() {
                Some(map) if !map.is_empty() => {
                    let mut names: Vec<&str> = map.keys().map(String::as_str).collect();
                    names.truncate(8);
                    names.join(", ")
                }
                Some(_) => "empty".to_owned(),
                None => "not an object".to_owned(),
            }
        }
        let mut text = format!("top-level: [{}]", keys(config));
        if let Some(map) = config.as_object() {
            for (name, section) in map.iter().take(3) {
                if section.is_object() {
                    text.push_str(&format!("; {name}: [{}]", keys(section)));
                }
            }
        }
        text
    }

    /// The real path of the wallpaper file named in the config. Tried as it is, then
    /// relative to Wallpaper Engine's folder, then (for a Steam folder that moved, or a
    /// Windows path seen from Linux) by its `steamapps/...` part in each Steam library.
    fn locate(path: &str, engine: &Path, libraries: &[PathBuf]) -> Option<PathBuf> {
        let normal = path.replace('\\', "/");
        let direct = PathBuf::from(&normal);
        if direct.is_file() {
            return Some(direct);
        }
        let relative = engine.join(normal.trim_start_matches("./"));
        if relative.is_file() {
            return Some(relative);
        }
        let rest = &normal[normal.to_ascii_lowercase().find("steamapps/")?..];
        libraries
            .iter()
            .map(|lib| lib.join(rest))
            .find(|p| p.is_file())
    }

    /// The picture to show for a wallpaper, given its main file. Its `project.json` is in
    /// the same folder.
    pub fn from_file(file: &Path) -> Result<Found, String> {
        let folder = file.parent().unwrap_or(Path::new("."));
        let project = folder.join("project.json");
        if !project.is_file() {
            // A plain picture needs no project: show it.
            if is_picture(file) {
                return Ok(Found {
                    video: None,
                    note: format!("Showing {} from Wallpaper Engine.", file_name(file)),
                    image: file.to_owned(),
                });
            }
            return Err(format!(
                "there is no project.json next to {}, so the wallpaper's preview picture can't be found",
                file.display()
            ));
        }
        from_project(&project)
    }

    /// The picture to show for a wallpaper project.
    pub fn from_project(project: &Path) -> Result<Found, String> {
        let info = read_json(project)?;
        let folder = project.parent().unwrap_or(Path::new("."));
        let title = field(&info, "title").unwrap_or("your wallpaper").to_owned();
        let kind = field(&info, "type").unwrap_or("").to_ascii_lowercase();
        // A wallpaper whose main file is a picture is shown at full size.
        if let Some(file) = field(&info, "file").map(|f| folder.join(f))
            && is_picture(&file)
            && file.is_file()
        {
            return Ok(Found {
                video: None,
                note: format!("Showing \"{title}\" from Wallpaper Engine."),
                image: file,
            });
        }
        // The preview is named in project.json; if not, it is one of the usual names.
        let preview = field(&info, "preview")
            .map(|f| folder.join(f))
            .into_iter()
            .chain(
                ["preview.jpg", "preview.png", "preview.gif", "preview.webp"]
                    .map(|n| folder.join(n)),
            )
            .find(|p| is_picture(p) && p.is_file())
            .ok_or_else(|| format!("\"{title}\" has no preview picture to show"))?;
        // A video wallpaper plays when this build has the media feature.
        let video = field(&info, "file")
            .map(|f| folder.join(f))
            .filter(|f| kind == "video" && is_video(f) && f.is_file());
        if let Some(video) = video {
            let playing = cfg!(feature = "media");
            return Ok(Found {
                note: if playing {
                    format!("Playing \"{title}\" (video wallpaper, muted, looping).")
                } else {
                    format!(
                        "Showing the preview picture of \"{title}\". It is a video wallpaper; \
                         build the browser with `--features media` to play it."
                    )
                },
                image: preview,
                video: playing.then_some(video),
            });
        }
        let why = match kind.as_str() {
            "video" => "a video wallpaper the browser can't play",
            "scene" => "a scene wallpaper, which only Wallpaper Engine can play",
            "web" => "a web wallpaper; animated ones don't play yet",
            "application" => "a program wallpaper, which only Wallpaper Engine can run",
            _ => "a wallpaper type the browser can't play",
        };
        Ok(Found {
            video: None,
            note: format!(
                "Showing the preview picture of \"{title}\" ({why}). Previews are small, \
                 so a little blur looks best."
            ),
            image: preview,
        })
    }

    /// Where Steam might be: the Steam folder from the environment, the Windows registry,
    /// and the usual places (on every drive on Windows). Only folders that exist are kept.
    fn steam_roots() -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        if let Some(dir) = std::env::var_os("CUSTOM_BROWSER_STEAM") {
            roots.push(PathBuf::from(dir));
        }
        #[cfg(windows)]
        {
            roots.extend(windows_registry_steam());
            for var in ["ProgramFiles(x86)", "ProgramFiles"] {
                if let Some(dir) = std::env::var_os(var) {
                    roots.push(PathBuf::from(dir).join("Steam"));
                }
            }
            for drive in b'A'..=b'Z' {
                let d = drive as char;
                for tail in [
                    "Steam",
                    "SteamLibrary",
                    r"Program Files (x86)\Steam",
                    r"Program Files\Steam",
                    r"Games\Steam",
                    r"Games\SteamLibrary",
                ] {
                    roots.push(PathBuf::from(format!(r"{d}:\{tail}")));
                }
            }
        }
        #[cfg(unix)]
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            roots.push(home.join(".steam/steam"));
            roots.push(home.join(".local/share/Steam"));
            roots.push(home.join(".var/app/com.valvesoftware.Steam/data/Steam"));
        }
        let mut seen = Vec::new();
        roots.retain(|r| {
            let key = r.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
            r.is_dir() && !seen.contains(&key) && {
                seen.push(key);
                true
            }
        });
        roots
    }

    /// Steam's own folder from the Windows registry (it is wherever Steam was installed,
    /// often not `Program Files`). Uses the built-in `reg` tool, so no extra crate.
    #[cfg(windows)]
    fn windows_registry_steam() -> Vec<PathBuf> {
        use std::os::windows::process::CommandExt;
        let mut found = Vec::new();
        for (key, value) in [
            (r"HKCU\Software\Valve\Steam", "SteamPath"),
            (r"HKLM\SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
            (r"HKLM\SOFTWARE\Valve\Steam", "InstallPath"),
        ] {
            // CREATE_NO_WINDOW: no console window flashes up.
            let Ok(out) = std::process::Command::new("reg")
                .args(["query", key, "/v", value])
                .creation_flags(0x0800_0000)
                .output()
            else {
                continue;
            };
            if let Some(path) = registry_value(&String::from_utf8_lossy(&out.stdout), value) {
                found.push(PathBuf::from(path));
            }
        }
        found
    }

    /// The data of `value` in the text `reg query` prints: `    SteamPath    REG_SZ    c:\steam`.
    #[cfg(any(windows, test))]
    pub fn registry_value(output: &str, value: &str) -> Option<String> {
        output.lines().find_map(|line| {
            let line = line.trim();
            let rest = line.strip_prefix(value)?.trim_start();
            let data = rest.strip_prefix("REG_SZ")?.trim();
            (!data.is_empty()).then(|| data.to_owned())
        })
    }

    /// Every Steam library: each Steam folder plus the extra ones listed in its
    /// `libraryfolders.vdf` (games can be installed on other drives).
    fn libraries(roots: &[PathBuf]) -> Vec<PathBuf> {
        let mut libraries = Vec::new();
        for root in roots {
            libraries.push(root.clone());
            if let Ok(text) = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
                libraries.extend(vdf_paths(&text).into_iter().map(PathBuf::from));
            }
        }
        let mut seen = Vec::new();
        libraries.retain(|l| {
            let key = l.to_string_lossy().replace('\\', "/").to_ascii_lowercase();
            !seen.contains(&key) && {
                seen.push(key);
                true
            }
        });
        libraries
    }

    /// Wallpaper Engine's folder: named by its Steam `appmanifest` (`installdir`), else the
    /// usual `steamapps/common/wallpaper_engine`.
    fn engine_folder(libraries: &[PathBuf]) -> Option<PathBuf> {
        libraries.iter().find_map(|lib| {
            let steamapps = lib.join("steamapps");
            let manifest = steamapps.join(format!("appmanifest_{APP_ID}.acf"));
            let named = std::fs::read_to_string(manifest)
                .ok()
                .and_then(|text| acf_value(&text, "installdir"))
                .map(|dir| steamapps.join("common").join(dir));
            named
                .into_iter()
                .chain(std::iter::once(steamapps.join("common/wallpaper_engine")))
                .find(|p| p.join("config.json").is_file() || p.join("wallpaper64.exe").is_file())
        })
    }

    /// Every wallpaper installed: your Workshop downloads and the ones Wallpaper Engine
    /// ships and you made yourself. Only the small `project.json` files are read.
    pub fn list() -> Vec<Wallpaper> {
        let libraries = libraries(&steam_roots());
        let mut folders = Vec::new();
        for lib in &libraries {
            folders.extend(subfolders(
                &lib.join("steamapps/workshop/content").join(APP_ID),
            ));
        }
        if let Some(engine) = engine_folder(&libraries) {
            for sub in ["defaultprojects", "myprojects"] {
                folders.extend(subfolders(&engine.join("projects").join(sub)));
            }
        }
        let mut found = Vec::new();
        for folder in folders {
            let project = folder.join("project.json");
            if let Ok(info) = read_json(&project) {
                found.push(Wallpaper {
                    title: field(&info, "title").unwrap_or("Untitled").to_owned(),
                    kind: field(&info, "type").unwrap_or("").to_ascii_lowercase(),
                    item: project.display().to_string(),
                });
            }
        }
        list_sorted(found)
    }

    /// A `"key"  "value"` line of a Steam `.acf` or `.vdf` file.
    pub fn acf_value(text: &str, key: &str) -> Option<String> {
        text.lines().find_map(|line| {
            let mut parts = line.split('"').filter(|p| !p.trim().is_empty());
            (parts.next()?.eq_ignore_ascii_case(key)).then(|| parts.next().map(str::to_owned))?
        })
    }

    /// The `"path"` values in Steam's `libraryfolders.vdf`.
    pub fn vdf_paths(text: &str) -> Vec<String> {
        text.lines()
            .filter_map(|line| {
                let mut parts = line.split('"').filter(|p| !p.trim().is_empty());
                (parts.next()? == "path").then(|| parts.next())?
            })
            .map(|p| p.replace("\\\\", "\\"))
            .collect()
    }
}

/// Lively Wallpaper (free, open source, Windows). `WallpaperLayout.json` in its data
/// folder lists the wallpaper on each screen by its folder; each wallpaper folder has a
/// `LivelyInfo.json` that says its type and names its files.
pub mod lively {
    use super::*;

    pub fn find() -> Result<Found, String> {
        let layout = data_folders()
            .into_iter()
            .map(|d| d.join("WallpaperLayout.json"))
            .find(|p| p.is_file())
            .ok_or("Lively Wallpaper was not found, or it has no wallpaper set yet.")?;
        let layout = read_json(&layout)?;
        let folder = layout
            .as_array()
            .into_iter()
            .flatten()
            .find_map(|screen| field(screen, "LivelyInfoPath"))
            .ok_or("Lively has no wallpaper set yet. Pick one in Lively.")?;
        let mut folder = PathBuf::from(folder);
        if folder.is_file() {
            folder.pop();
        }
        from_folder(&folder)
    }

    /// Every wallpaper in Lively's library (and the ones you added), by folder.
    pub fn list() -> Vec<Wallpaper> {
        let mut roots = Vec::new();
        for data in data_folders() {
            roots.push(data.join("Library/wallpapers"));
            // Lively's settings can move the library somewhere else.
            if let Ok(settings) = read_json(&data.join("Settings.json"))
                && let Some(dir) = field(&settings, "WallpaperDir")
            {
                roots.push(Path::new(dir).join("wallpapers"));
                roots.push(PathBuf::from(dir));
            }
        }
        let mut found = Vec::new();
        for root in roots {
            for folder in subfolders(&root) {
                if let Ok(info) = read_json(&folder.join("LivelyInfo.json")) {
                    let kind = type_name(
                        info.as_object()
                            .and_then(|m| m.iter().find(|(k, _)| k.eq_ignore_ascii_case("type")))
                            .map(|(_, v)| v),
                    );
                    found.push(Wallpaper {
                        title: field(&info, "Title").unwrap_or("Untitled").to_owned(),
                        kind,
                        item: folder.display().to_string(),
                    });
                }
            }
        }
        list_sorted(found)
    }

    /// Lively's wallpaper types, numbered as Lively saves them.
    fn type_name(value: Option<&serde_json::Value>) -> String {
        const NAMES: [&str; 12] = [
            "app",
            "web",
            "webaudio",
            "url",
            "bizhawk",
            "unity",
            "godot",
            "video",
            "gif",
            "unityaudio",
            "videostream",
            "picture",
        ];
        match value {
            Some(serde_json::Value::Number(n)) => n
                .as_u64()
                .and_then(|i| NAMES.get(i as usize))
                .map_or("unknown", |n| n)
                .to_owned(),
            Some(serde_json::Value::String(s)) => s.to_ascii_lowercase(),
            _ => "unknown".to_owned(),
        }
    }

    /// The picture to show for a wallpaper folder.
    pub fn from_folder(folder: &Path) -> Result<Found, String> {
        let info = read_json(&folder.join("LivelyInfo.json"))?;
        let title = field(&info, "Title").unwrap_or("your wallpaper").to_owned();
        let kind = type_name(
            info.as_object()
                .and_then(|m| m.iter().find(|(k, _)| k.eq_ignore_ascii_case("type")))
                .map(|(_, v)| v),
        );
        let absolute = info
            .get("IsAbsolutePath")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);
        let resolve = |name: &str| {
            let path = PathBuf::from(name);
            if absolute && path.is_absolute() {
                path
            } else {
                folder.join(name)
            }
        };
        // Picture and GIF wallpapers are pictures themselves: shown at full size.
        if let Some(file) = field(&info, "FileName").map(resolve)
            && is_picture(&file)
            && file.is_file()
        {
            return Ok(Found {
                video: None,
                note: format!("Showing \"{title}\" from Lively."),
                image: file,
            });
        }
        let still = ["Preview", "Thumbnail"]
            .into_iter()
            .filter_map(|key| field(&info, key))
            .map(|name| folder.join(name))
            .find(|p| is_picture(p) && p.is_file())
            .ok_or_else(|| format!("\"{title}\" has no preview picture to show"))?;
        let why = match kind.as_str() {
            "video" | "videostream" => "a video wallpaper; videos don't play yet",
            "web" | "webaudio" | "url" => "a web wallpaper; animated ones don't play yet",
            _ => "a wallpaper type only Lively can play",
        };
        Ok(Found {
            video: None,
            note: format!("Showing the preview picture of \"{title}\" ({why})."),
            image: still,
        })
    }

    /// Lively's data folder: `%LOCALAPPDATA%\Lively Wallpaper` for the installer version,
    /// or inside `%LOCALAPPDATA%\Packages\...` for the Microsoft Store version.
    fn data_folders() -> Vec<PathBuf> {
        let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
            return Vec::new();
        };
        let mut folders = vec![local.join("Lively Wallpaper")];
        if let Ok(entries) = std::fs::read_dir(local.join("Packages")) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.contains("livelywallpaper") {
                    folders.push(entry.path().join("LocalCache/Local/Lively Wallpaper"));
                }
            }
        }
        folders
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("backdrop-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn write_png(path: &Path, w: u32, h: u32) {
        image::RgbaImage::from_pixel(w, h, image::Rgba([10, 20, 30, 255]))
            .save(path)
            .unwrap();
    }

    #[test]
    fn fit_shows_the_whole_picture_centred() {
        let area = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 100.0));
        let square = contain_rect(egui::vec2(50.0, 50.0), area);
        assert_eq!(square.size(), egui::vec2(100.0, 100.0));
        assert_eq!(square.center(), area.center());
        let wide = contain_rect(egui::vec2(400.0, 100.0), area);
        assert_eq!(wide.size(), egui::vec2(200.0, 50.0));
        assert_eq!(Settings::parse("{}").unwrap().fit, Fit::Fit);
        let fill = Settings::parse(r#"{"fit":"fill"}"#).unwrap();
        assert_eq!(fill.fit, Fit::Fill);
        assert!(fill.to_file_text().contains("fill"));
    }

    #[test]
    fn cover_keeps_the_picture_shape() {
        let wide = cover_uv(egui::vec2(200.0, 100.0), egui::vec2(100.0, 100.0));
        assert_eq!(wide.width(), 0.5);
        assert_eq!(wide.height(), 1.0);
        let tall = cover_uv(egui::vec2(100.0, 100.0), egui::vec2(200.0, 100.0));
        assert_eq!(tall.width(), 1.0);
        assert_eq!(tall.height(), 0.5);
    }

    #[test]
    fn settings_round_trip_and_checks() {
        let s = Settings::parse(r#"{ "source": "wallpaper-engine" }"#).unwrap();
        assert_eq!(s.source, Source::WallpaperEngine);
        assert_eq!(Settings::parse(&s.to_file_text()).unwrap(), s);
        assert!(Settings::parse(r#"{ "source": "image" }"#).is_err());
        assert!(Settings::parse(r#"{ "source": "video" }"#).is_err());
        assert!(Settings::parse(r#"{ "colour": "red" }"#).is_err());
        let missing = Settings::load(Path::new("no/such/backdrop.json")).unwrap();
        assert_eq!(missing.source, Source::None);
    }

    #[test]
    fn wallpaper_engine_real_layouts() {
        // A real config: the user's section holds `wallpaperconfig` directly, the monitor
        // is a device path, the main file is a scene.pkg, and a playlist sits beside it.
        let real = serde_json::json!({
            "famdi": {
                "general": { "language": "en" },
                "playlists": [],
                "wallpaperconfig": {
                    "layout": 0,
                    "profile": "",
                    "selectedwallpapers": {
                        "//?/DISPLAY#GSM5A90#5&1fc1427d&6&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}": {
                            "file": "C:/Program Files/Steam/steamapps/workshop/content/431960/1552273169/scene.pkg",
                            "playlist": { "items": [], "name": "", "settings": { "delay": 5 } }
                        }
                    }
                },
                "wallpaperconfigrecent": []
            },
            "version": 1,
            "wallpaperproperties": []
        });
        assert_eq!(
            wallpaper_engine::selected_file(&real).unwrap(),
            "C:/Program Files/Steam/steamapps/workshop/content/431960/1552273169/scene.pkg"
        );
        // Upper-case key names, as some versions write them.
        let shouting = serde_json::json!({ "U": { "WallpaperConfig": { "SelectedWallpapers": {
            "Monitor0": { "File": "C:/a/b/c.mp4" } } } } });
        assert_eq!(
            wallpaper_engine::selected_file(&shouting).unwrap(),
            "C:/a/b/c.mp4"
        );
        // An empty current selection falls back to the most recent saved one.
        let recent = serde_json::json!({ "u": {
            "wallpaperconfig": { "selectedwallpapers": {} },
            "wallpaperconfigrecent": [ { "title": "x", "config": { "selectedwallpapers": {
                "M": { "file": "C:/r/s/t.mp4" } } } } ] } });
        assert_eq!(
            wallpaper_engine::selected_file(&recent).unwrap(),
            "C:/r/s/t.mp4"
        );
        // A playlist item that is an object.
        let object = serde_json::json!({ "u": { "wallpaperconfig": { "selectedwallpapers": {
            "M": { "file": "", "playlist": { "items": [ { "file": "C:/p/q/r.mp4" } ] } } } } } });
        assert_eq!(
            wallpaper_engine::selected_file(&object).unwrap(),
            "C:/p/q/r.mp4"
        );
        // Nothing selected: the message says what the config does hold.
        let none =
            serde_json::json!({ "famdi": { "general": {}, "wallpaperconfig": {} }, "version": 1 });
        assert!(wallpaper_engine::selected_file(&none).is_none());
        let described = wallpaper_engine::describe_config(&none);
        assert!(
            described.contains("famdi") && described.contains("wallpaperconfig"),
            "{described}"
        );
    }

    #[test]
    fn wallpaper_engine_config_and_projects() {
        // `file` is the wallpaper's main file (here a video), as on a real install.
        let config = serde_json::json!({
            "steamuser": {
                "general": {
                    "browser": { "lastselectedmonitor": "Monitor1" },
                    "wallpaperconfig": {
                        "layout": 0,
                        "selectedwallpapers": {
                            "Monitor0": { "file": "C:/Program Files/Steam/steamapps/workshop/content/431960/1/a.mp4" },
                            "Monitor1": { "file": "D:/SteamLibrary/steamapps/workshop/content/431960/2/scene.pkg" }
                        }
                    }
                }
            }
        });
        assert_eq!(
            wallpaper_engine::selected_file(&config).unwrap(),
            "D:/SteamLibrary/steamapps/workshop/content/431960/2/scene.pkg"
        );
        // Without a last-used monitor, and with a playlist and no `file`.
        let playlist = serde_json::json!({ "u": { "general": { "wallpaperconfig": { "selectedwallpapers": {
            "M": { "playlist": { "items": ["C:/x/y/project.json"] } } } } } } });
        assert_eq!(
            wallpaper_engine::selected_file(&playlist).unwrap(),
            "C:/x/y/project.json"
        );
        assert!(wallpaper_engine::selected_file(&serde_json::json!({})).is_none());

        let dir = temp_dir("we");
        write_png(&dir.join("preview.gif"), 4, 4);
        std::fs::write(
            dir.join("project.json"),
            "\u{feff}{\"title\":\"Rain\",\"type\":\"Video\",\"file\":\"rain.mp4\",\"preview\":\"preview.gif\"}",
        )
        .unwrap();
        // Starting from the main file, the project.json beside it is found.
        let found = wallpaper_engine::from_file(&dir.join("rain.mp4")).unwrap();
        assert_eq!(found.image, dir.join("preview.gif"));
        assert!(found.note.contains("video"), "{}", found.note);
        // No "preview" in project.json: the usual name is tried.
        std::fs::write(
            dir.join("project.json"),
            r#"{"title":"Rain","type":"scene","file":"scene.pkg"}"#,
        )
        .unwrap();
        let found = wallpaper_engine::from_file(&dir.join("scene.pkg")).unwrap();
        assert_eq!(found.image, dir.join("preview.gif"));
        // No project.json and not a picture: a clear message.
        let empty = temp_dir("we-empty");
        let err = wallpaper_engine::from_file(&empty.join("x.mp4")).unwrap_err();
        assert!(err.contains("no project.json"), "{err}");

        let vdf =
            "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}";
        assert_eq!(wallpaper_engine::vdf_paths(vdf), vec!["D:\\SteamLibrary"]);
        assert_eq!(
            wallpaper_engine::acf_value("\t\"installdir\"\t\t\"wallpaper_engine\"", "installdir")
                .unwrap(),
            "wallpaper_engine"
        );
        let reg = "\r\nHKEY_CURRENT_USER\\Software\\Valve\\Steam\r\n    SteamPath    REG_SZ    d:/my games/steam\r\n";
        assert_eq!(
            wallpaper_engine::registry_value(reg, "SteamPath").unwrap(),
            "d:/my games/steam"
        );
        std::fs::remove_dir_all(&dir).unwrap();
        std::fs::remove_dir_all(&empty).unwrap();
    }

    #[test]
    fn lively_pictures_and_previews() {
        let dir = temp_dir("lively");
        write_png(&dir.join("photo.png"), 4, 4);
        write_png(&dir.join("thumbnail.png"), 2, 2);
        std::fs::write(
            dir.join("LivelyInfo.json"),
            r#"{"Title":"Photo","Type":11,"FileName":"photo.png","Thumbnail":"thumbnail.png"}"#,
        )
        .unwrap();
        assert_eq!(
            lively::from_folder(&dir).unwrap().image,
            dir.join("photo.png")
        );
        std::fs::write(
            dir.join("LivelyInfo.json"),
            r#"{"Title":"Waves","Type":7,"FileName":"waves.mp4","Preview":"preview.mp4","Thumbnail":"thumbnail.png"}"#,
        )
        .unwrap();
        let found = lively::from_folder(&dir).unwrap();
        assert_eq!(found.image, dir.join("thumbnail.png"));
        assert!(found.note.contains("video"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn decode_shrinks_big_and_blurred_pictures() {
        let dir = temp_dir("decode");
        let path = dir.join("big.png");
        write_png(&path, 3000, 1500);
        let picture = decode(&path, 0.0, MAX_SIDE).unwrap();
        assert_eq!(picture.size, [1920, 960]);
        assert_eq!(picture.rgba.len(), 1920 * 960 * 4);
        let blurred = decode(&path, 8.0, MAX_SIDE).unwrap();
        assert_eq!(blurred.size[0], 384);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

#[cfg(test)]
mod size_tests {
    use super::*;

    #[test]
    fn default_size_is_not_written_and_others_round_trip() {
        let settings = Settings::default();
        assert_eq!(settings.max_size, 1920);
        assert!(!settings.to_file_text().contains("max_size"));
        let big = Settings::parse(r#"{ "max_size": 3840 }"#).unwrap();
        assert_eq!(Settings::parse(&big.to_file_text()).unwrap().max_size, 3840);
        assert_eq!(Settings::parse("{}").unwrap().max_size, 1920);
    }
}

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
/// once when they load, which keeps memory use down (a 4K picture would be 33 MB).
pub const MAX_SIDE: u32 = 2560;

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

/// The contents of `settings/backdrop.json`, and the `backdrop` part of a backdrop pack.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub source: Source,
    /// The picture file, for `"source": "image"`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub image: String,
    /// For `wallpaper-engine` and `lively`: one particular wallpaper (the path of its
    /// `project.json`, or of its Lively folder). Empty means whatever is picked in the app.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub item: String,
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
type Loaded = Result<(Option<Picture>, String), String>;

/// The backdrop as the running browser sees it: its settings, the picture on the GPU, and
/// the loading job, if one is running.
pub struct Backdrop {
    pub settings: Settings,
    path: PathBuf,
    /// What the theme editor says about the backdrop: a note, or what went wrong.
    pub status: Result<String, String>,
    texture: Option<egui::TextureHandle>,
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
            pending: None,
            loaded_blur: 0.0,
            wanted_blur: 0.0,
            again: false,
            wake: Arc::new(wake),
        }
    }

    /// A picture is showing.
    pub fn has_picture(&self) -> bool {
        self.texture.is_some()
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
                    None => Ok((None, String::new())),
                    Some(found) => decode(&found.image, blur).map(|p| (Some(p), found.note)),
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
        let Some(rx) = &self.pending else {
            return false;
        };
        let Ok(loaded) = rx.try_recv() else {
            return false;
        };
        self.pending = None;
        match loaded {
            Ok((picture, note)) => {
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
    pub fn paint(&self, ctx: &egui::Context, t: &Tokens) {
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
        if let Some(texture) = &self.texture {
            painter.image(
                texture.id(),
                rect,
                cover_uv(texture.resolution_vec2(), rect.size()),
                egui::Color32::WHITE,
            );
            painter.rect_filled(rect, 0.0, egui::Color32::from(t.color.backdrop_dim));
        }
    }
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
pub fn decode(path: &Path, blur: f32) -> Result<Picture, String> {
    let image = image::ImageReader::open(path)
        .and_then(|r| r.with_guessed_format())
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?
        .decode()
        .map_err(|e| format!("cannot read the picture {}: {e}", file_name(path)))?;
    let longest = image.width().max(image.height()).max(1);
    let mut target = longest.min(MAX_SIDE);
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
/// each monitor as the path of that wallpaper's `project.json`; the project says what
/// kind of wallpaper it is and names its files.
pub mod wallpaper_engine {
    use super::*;

    pub fn find() -> Result<Found, String> {
        let libraries = steam_libraries();
        let config = libraries
            .iter()
            .map(|lib| lib.join("steamapps/common/wallpaper_engine/config.json"))
            .find(|p| p.is_file())
            .ok_or(
                "Wallpaper Engine was not found. It is looked for in your Steam folders; \
                 is it installed through Steam?",
            )?;
        let config = read_json(&config)?;
        let project = selected_project(&config)
            .ok_or("Wallpaper Engine has no wallpaper picked yet. Pick one in Wallpaper Engine.")?;
        let project = locate(&project, &libraries).ok_or_else(|| {
            format!("the wallpaper picked in Wallpaper Engine ({project}) was not found")
        })?;
        from_project(&project)
    }

    /// Every wallpaper installed: your Workshop downloads and the ones Wallpaper Engine
    /// ships and you made yourself. Only the small `project.json` files are read.
    pub fn list() -> Vec<Wallpaper> {
        let mut found = Vec::new();
        for lib in steam_libraries() {
            let mut folders = subfolders(&lib.join("steamapps/workshop/content/431960"));
            for sub in ["defaultprojects", "myprojects"] {
                folders.extend(subfolders(
                    &lib.join("steamapps/common/wallpaper_engine/projects")
                        .join(sub),
                ));
            }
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
        }
        list_sorted(found)
    }

    /// The `project.json` of the wallpaper on the first monitor. In `config.json` it sits
    /// under `<your name>.wallpaperconfig.selectedwallpapers.<monitor>.file`; the layout
    /// has changed between versions, so this looks for any `file` under
    /// `selectedwallpapers` first, then any `file` that ends in `project.json`.
    pub fn selected_project(config: &serde_json::Value) -> Option<String> {
        fn files(value: &serde_json::Value, out: &mut Vec<String>) {
            match value {
                serde_json::Value::Object(map) => {
                    for (key, value) in map {
                        match value.as_str() {
                            Some(s) if key == "file" && s.ends_with("project.json") => {
                                out.push(s.to_owned())
                            }
                            _ => files(value, out),
                        }
                    }
                }
                serde_json::Value::Array(items) => items.iter().for_each(|v| files(v, out)),
                _ => {}
            }
        }
        fn selected(value: &serde_json::Value) -> Option<&serde_json::Value> {
            let map = value.as_object()?;
            map.get("selectedwallpapers")
                .or_else(|| map.values().find_map(selected))
        }
        let mut out = Vec::new();
        if let Some(section) = selected(config) {
            files(section, &mut out);
        }
        if out.is_empty() {
            files(config, &mut out);
        }
        out.into_iter().next()
    }

    /// The real path of a `project.json` named in the config. It is usually right as it
    /// is; if Steam moved, or the path is a Windows path seen from Linux, it is looked up
    /// again from its `steamapps/...` part in each Steam library.
    fn locate(path: &str, libraries: &[PathBuf]) -> Option<PathBuf> {
        let direct = PathBuf::from(path);
        if direct.is_file() {
            return Some(direct);
        }
        let normal = path.replace('\\', "/");
        let rest = &normal[normal.to_ascii_lowercase().find("steamapps/")?..];
        libraries
            .iter()
            .map(|lib| lib.join(rest))
            .find(|p| p.is_file())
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
                note: format!("Showing \"{title}\" from Wallpaper Engine."),
                image: file,
            });
        }
        let preview = field(&info, "preview")
            .map(|f| folder.join(f))
            .filter(|p| is_picture(p) && p.is_file())
            .ok_or_else(|| format!("\"{title}\" has no preview picture to show"))?;
        let why = match kind.as_str() {
            "video" => "a video wallpaper; videos don't play yet",
            "scene" => "a scene wallpaper, which only Wallpaper Engine can play",
            "web" => "a web wallpaper; animated ones don't play yet",
            "application" => "a program wallpaper, which only Wallpaper Engine can run",
            _ => "a wallpaper type the browser can't play",
        };
        Ok(Found {
            note: format!(
                "Showing the preview picture of \"{title}\" ({why}). Previews are small, \
                 so a little blur looks best."
            ),
            image: preview,
        })
    }

    /// Steam's own folder, plus every extra library folder listed in its
    /// `libraryfolders.vdf` (games can be installed on other drives).
    fn steam_libraries() -> Vec<PathBuf> {
        let mut roots: Vec<PathBuf> = Vec::new();
        #[cfg(windows)]
        {
            for var in ["ProgramFiles(x86)", "ProgramFiles"] {
                if let Some(dir) = std::env::var_os(var) {
                    roots.push(PathBuf::from(dir).join("Steam"));
                }
            }
            roots.push(PathBuf::from(r"C:\Program Files (x86)\Steam"));
        }
        #[cfg(unix)]
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            roots.push(home.join(".steam/steam"));
            roots.push(home.join(".local/share/Steam"));
            roots.push(home.join(".var/app/com.valvesoftware.Steam/data/Steam"));
        }
        let mut libraries = Vec::new();
        for root in roots.into_iter().filter(|r| r.is_dir()) {
            if let Ok(text) = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) {
                libraries.extend(vdf_paths(&text).into_iter().map(PathBuf::from));
            }
            libraries.push(root);
        }
        libraries.dedup();
        libraries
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
    fn wallpaper_engine_config_and_projects() {
        let config = serde_json::json!({
            "mason": {
                "general": { "file": "x/project.json" },
                "wallpaperconfig": {
                    "selectedwallpapers": {
                        "Monitor0": { "file": "C:/Steam/steamapps/workshop/content/431960/1/project.json" }
                    }
                }
            }
        });
        assert_eq!(
            wallpaper_engine::selected_project(&config).unwrap(),
            "C:/Steam/steamapps/workshop/content/431960/1/project.json"
        );
        assert!(wallpaper_engine::selected_project(&serde_json::json!({})).is_none());

        let dir = temp_dir("we");
        write_png(&dir.join("preview.gif.png"), 4, 4);
        std::fs::write(
            dir.join("project.json"),
            "\u{feff}{\"title\":\"Rain\",\"type\":\"Video\",\"file\":\"rain.mp4\",\"preview\":\"preview.gif.png\"}",
        )
        .unwrap();
        let found = wallpaper_engine::from_project(&dir.join("project.json")).unwrap();
        assert_eq!(found.image, dir.join("preview.gif.png"));
        assert!(found.note.contains("video"), "{}", found.note);

        let vdf =
            "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"D:\\\\SteamLibrary\"\n\t}\n}";
        assert_eq!(wallpaper_engine::vdf_paths(vdf), vec!["D:\\SteamLibrary"]);
        std::fs::remove_dir_all(&dir).unwrap();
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
        let picture = decode(&path, 0.0).unwrap();
        assert_eq!(picture.size, [2560, 1280]);
        assert_eq!(picture.rgba.len(), 2560 * 1280 * 4);
        let blurred = decode(&path, 8.0).unwrap();
        assert_eq!(blurred.size[0], 512);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

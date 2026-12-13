//! The Themes tabs of the theme panel: your own themes (as many as you like) and the
//! wallpaper themes from Wallpaper Engine and Lively.
//!
//! A theme is a `theme` plugin pack, a small file in the plugins folder (see
//! [`crate::plugins`]). Saving "this look" writes a new `my-<name>.plugin.json` with the
//! current design tokens and background in it, so there is no limit on how many you make
//! except your disk. Using a theme loads those tokens and background back.
//!
//! A wallpaper theme is one wallpaper from Wallpaper Engine or Lively used as the
//! background (see [`crate::backdrop`]); it sits on top of whichever colour theme is on.
//!
//! Nothing here runs unless the panel is open. The wallpaper lists are read once on a
//! short-lived thread when a tab is first opened, and kept as plain text rows (no pictures,
//! so even a library of hundreds costs a few kilobytes).

use std::path::PathBuf;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use egui::{RichText, Ui};

use crate::backdrop::{self, Backdrop, Fit, Settings, Source, Wallpaper};
use crate::plugins::{self, Active, Kind, Pack};
use crate::theme::Tokens;

/// Prefix of the ids of themes you made, so they can be told from installed ones.
pub const MINE: &str = "my-";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tab {
    #[default]
    Themes,
    Picture,
    WallpaperEngine,
    Lively,
    Fonts,
    Edit,
}

impl Tab {
    pub const ALL: [Tab; 6] = [
        Tab::Themes,
        Tab::Picture,
        Tab::WallpaperEngine,
        Tab::Lively,
        Tab::Fonts,
        Tab::Edit,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Tab::Themes => "Themes",
            Tab::Picture => "Picture",
            Tab::WallpaperEngine => "Wallpaper Engine",
            Tab::Lively => "Lively",
            Tab::Fonts => "Fonts",
            Tab::Edit => "Edit",
        }
    }
}

/// One app's wallpaper list, read when its tab is first opened.
#[derive(Default)]
enum Wallpapers {
    #[default]
    NotRead,
    Reading(Receiver<Vec<Wallpaper>>),
    Ready(Vec<Wallpaper>),
}

impl Wallpapers {
    fn start(&mut self, source: Source, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("wallpaper-list".to_owned())
            .spawn(move || {
                let list = match source {
                    Source::WallpaperEngine => backdrop::wallpaper_engine::list(),
                    _ => backdrop::lively::list(),
                };
                let _ = tx.send(list);
                ctx.request_repaint();
            });
        *self = match spawned {
            Ok(_) => Wallpapers::Reading(rx),
            Err(_) => Wallpapers::Ready(Vec::new()),
        };
    }

    fn poll(&mut self) {
        if let Wallpapers::Reading(rx) = self
            && let Ok(list) = rx.try_recv()
        {
            *self = Wallpapers::Ready(list);
        }
    }
}

/// A ready-made see-through look for the app background. A preset only sets the background
/// tokens (how dark the picture is dimmed, its blur, and how see-through the bar and the
/// buttons, tabs and address bar on it are), never the UI theme's colours or sizes, so it
/// goes with any theme.
pub struct Preset {
    pub name: &'static str,
    pub help: &'static str,
    /// Alpha of `color.backdrop_dim` (0 to 255): how much the picture is darkened.
    pub dim: u8,
    pub blur: f32,
    pub bar_opacity: f32,
    pub element_opacity: f32,
}

/// The preset looks shown on the Wallpaper Engine and Lively tabs.
pub const PRESETS: [Preset; 5] = [
    Preset {
        name: "Clear glass",
        help: "Nearly everything see-through; the wallpaper shows at full strength.",
        dim: 0x18,
        blur: 0.0,
        bar_opacity: 0.0,
        element_opacity: 0.3,
    },
    Preset {
        name: "Frosted glass",
        help: "A soft, blurred wallpaper with gentle backdrops behind the buttons.",
        dim: 0x40,
        blur: 24.0,
        bar_opacity: 0.0,
        element_opacity: 0.55,
    },
    Preset {
        name: "Dark glass",
        help: "A dimmed wallpaper, so text stays easy to read on bright pictures.",
        dim: 0x90,
        blur: 6.0,
        bar_opacity: 0.0,
        element_opacity: 0.6,
    },
    Preset {
        name: "Solid bar",
        help: "The wallpaper behind the page only; the tab strip and toolbar stay mostly solid.",
        dim: 0x4d,
        blur: 0.0,
        bar_opacity: 0.85,
        element_opacity: 0.0,
    },
    Preset {
        name: "Picture only",
        help: "No dimming, no blur and no backdrops: the bare wallpaper behind the controls.",
        dim: 0,
        blur: 0.0,
        bar_opacity: 0.0,
        element_opacity: 0.0,
    },
];

impl Preset {
    /// Set the background tokens to this preset's.
    pub fn apply(&self, tokens: &mut Tokens) {
        tokens.color.backdrop_dim.a = self.dim;
        tokens.backdrop.blur = self.blur;
        tokens.backdrop.chrome_opacity = self.bar_opacity;
        tokens.backdrop.element_opacity = self.element_opacity;
    }

    /// This preset is what the tokens have now.
    pub fn is_on(&self, tokens: &Tokens) -> bool {
        tokens.color.backdrop_dim.a == self.dim
            && (tokens.backdrop.blur - self.blur).abs() < 0.5
            && (tokens.backdrop.chrome_opacity - self.bar_opacity).abs() < 0.01
            && (tokens.backdrop.element_opacity - self.element_opacity).abs() < 0.01
    }
}

/// What the Themes tabs remember between frames.
#[derive(Default)]
pub struct Themes {
    /// The installed theme packs, read when the panel opens and after each change.
    installed: Option<Vec<Pack>>,
    name: String,
    /// The id waiting for a second click on Delete.
    confirm_delete: Option<String>,
    message: Option<Result<String, String>>,
    engine: Wallpapers,
    lively: Wallpapers,
}

impl Themes {
    /// The panel was opened or closed: read everything fresh next time.
    pub fn reset(&mut self) {
        self.installed = None;
        self.confirm_delete = None;
        self.message = None;
        self.engine = Wallpapers::NotRead;
        self.lively = Wallpapers::NotRead;
    }

    /// The Themes tab. Returns true when the tokens were replaced by a theme.
    pub fn themes_tab(
        &mut self,
        ui: &mut Ui,
        tokens: &mut Tokens,
        backdrop: &mut Backdrop,
    ) -> bool {
        let dir = plugins::plugins_dir();
        if self.installed.is_none() {
            self.installed = Some(read_themes(&dir));
        }
        let blur = tokens.backdrop.blur;
        let mut changed = false;
        let mut reread = false;

        ui.label(RichText::new("Make a theme").strong());
        ui.weak("Saves the colours, sizes and background you have now. Make as many as you like.");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text("Name, like \"Night owl\"")
                    .desired_width(180.0),
            );
            let ready = !self.name.trim().is_empty();
            if ui
                .add_enabled(ready, egui::Button::new("Save as new theme"))
                .clicked()
            {
                self.message = Some(save_new(&dir, &self.name, tokens, backdrop).map(|name| {
                    self.name.clear();
                    format!("Saved \"{name}\".")
                }));
                reread = true;
            }
        });
        if let Some(message) = &self.message {
            match message {
                Ok(text) => ui.weak(text.as_str()),
                Err(text) => ui.colored_label(ui.visuals().warn_fg_color, text.as_str()),
            };
        }
        ui.separator();

        let active = Active::load(&dir).theme;
        let mut use_id = None;
        let mut update_id = None;
        let mut delete_id = None;
        let themes = self.installed.clone().unwrap_or_default();
        if themes.is_empty() {
            ui.weak("No themes yet. Save one above, or install some from the Plugins panel.");
        }
        for pack in themes.iter().filter(|p| p.id.starts_with(MINE)) {
            self.row(
                ui,
                pack,
                &active,
                &mut use_id,
                &mut update_id,
                &mut delete_id,
            );
        }
        let installed: Vec<&Pack> = themes.iter().filter(|p| !p.id.starts_with(MINE)).collect();
        if !installed.is_empty() {
            ui.add_space(6.0);
            ui.label(RichText::new("Installed themes").strong());
            for pack in installed {
                self.row(
                    ui,
                    pack,
                    &active,
                    &mut use_id,
                    &mut update_id,
                    &mut delete_id,
                );
            }
        }

        if let Some(id) = use_id
            && let Some(pack) = themes.iter().find(|p| p.id == id)
        {
            match Tokens::from_json(&pack.theme_text().unwrap_or_default()) {
                Ok(new) => {
                    *tokens = new;
                    changed = true;
                    if let Some(settings) = &pack.backdrop {
                        backdrop.set(settings.clone(), tokens.backdrop.blur);
                    }
                    let mut now = Active::load(&dir);
                    now.theme = Some(pack.id.clone());
                    let _ = now.save(&dir);
                    self.message = Some(Ok(format!("\"{}\" is on.", pack.name)));
                }
                Err(e) => self.message = Some(Err(format!("{}: {e}", pack.name))),
            }
        }
        if let Some(id) = update_id
            && let Some(pack) = themes.iter().find(|p| p.id == id)
        {
            self.message = Some(
                write_pack(&dir, &pack.id, &pack.name, tokens, backdrop)
                    .map(|_| format!("\"{}\" now has the look you have now.", pack.name)),
            );
            let mut now = Active::load(&dir);
            now.theme = Some(pack.id.clone());
            let _ = now.save(&dir);
            reread = true;
        }
        if let Some(id) = delete_id {
            if self.confirm_delete.as_deref() == Some(&id) {
                self.confirm_delete = None;
                self.message = Some(
                    plugins::remove(&id, &dir)
                        .map(|()| "Deleted. The look on screen stays.".to_owned()),
                );
                reread = true;
            } else {
                self.confirm_delete = Some(id);
            }
        }
        if reread {
            self.installed = Some(read_themes(&dir));
        }
        let _ = blur;
        changed
    }

    fn row(
        &self,
        ui: &mut Ui,
        pack: &Pack,
        active: &Option<String>,
        use_id: &mut Option<String>,
        update_id: &mut Option<String>,
        delete_id: &mut Option<String>,
    ) {
        let on = active.as_deref() == Some(pack.id.as_str());
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(&pack.name).strong());
            if pack
                .backdrop
                .as_ref()
                .is_some_and(|b| b.source != Source::None)
            {
                ui.weak("with background");
            }
            if on {
                ui.add_enabled(false, egui::Button::new("In use").selected(true));
            } else if ui.button("Use").clicked() {
                *use_id = Some(pack.id.clone());
            }
            if pack.id.starts_with(MINE)
                && ui
                    .button("Update")
                    .on_hover_text("Replace this theme with the look you have now")
                    .clicked()
            {
                *update_id = Some(pack.id.clone());
            }
            let confirming = self.confirm_delete.as_deref() == Some(pack.id.as_str());
            if ui
                .button(if confirming {
                    "Really delete?"
                } else {
                    "Delete"
                })
                .clicked()
            {
                *delete_id = Some(pack.id.clone());
            }
        });
    }

    /// The Picture tab: a picture file of your own as the background.
    pub fn picture_tab(&mut self, ui: &mut Ui, backdrop: &mut Backdrop, blur: f32) {
        let mut settings = backdrop.settings.clone();
        ui.label("A picture of your own behind the tabs and toolbar.");
        ui.horizontal(|ui| {
            ui.label("File");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut settings.image)
                    .hint_text(r"C:\Users\you\Pictures\photo.jpg")
                    .desired_width(f32::INFINITY),
            );
            if edit.changed() {
                backdrop.settings.image = settings.image.clone();
            }
            // Load the picture when typing is done, not on every key.
            if edit.lost_focus() && !settings.image.trim().is_empty() {
                settings.source = Source::Image;
                settings.item.clear();
                backdrop.set(settings.clone(), blur);
            }
        });
        ui.weak("Or drop a picture file onto the window while this panel is open.");
        fit_row(ui, backdrop);
        background_status(ui, backdrop, blur);
    }

    /// The Wallpaper Engine or Lively tab: their wallpapers as themes.
    pub fn wallpaper_tab(
        &mut self,
        ui: &mut Ui,
        source: Source,
        backdrop: &mut Backdrop,
        tokens: &mut Tokens,
    ) -> bool {
        let blur = tokens.backdrop.blur;
        let mut tokens_changed = false;
        let (app, list) = match source {
            Source::WallpaperEngine => ("Wallpaper Engine", &mut self.engine),
            _ => ("Lively", &mut self.lively),
        };
        if matches!(list, Wallpapers::NotRead) {
            list.start(source, ui.ctx());
        }
        list.poll();
        let current = backdrop.settings.clone();
        let in_use = current.source == source;
        let mut choose: Option<String> = None;
        let mut turn_off = false;
        let mut look_again = false;

        ui.horizontal_wrapped(|ui| {
            let following = in_use && current.item.is_empty();
            if following {
                ui.add_enabled(
                    false,
                    egui::Button::new(format!("Following {app}")).selected(true),
                );
            } else if ui
                .button(format!("Follow {app}"))
                .on_hover_text(format!("Use whichever wallpaper is picked in {app}"))
                .clicked()
            {
                choose = Some(String::new());
            }
            if in_use && ui.button("Turn off").clicked() {
                turn_off = true;
            }
            if ui.small_button("Look again").clicked() {
                look_again = true;
            }
        });
        fit_row(ui, backdrop);
        background_status(ui, backdrop, blur);
        ui.separator();
        ui.label(RichText::new("Looks").strong());
        ui.weak("Ready-made see-through looks for the wallpaper. They change only the background, not your theme.");
        ui.horizontal_wrapped(|ui| {
            for preset in &PRESETS {
                let on = preset.is_on(tokens);
                if ui
                    .add(egui::Button::new(preset.name).selected(on))
                    .on_hover_text(preset.help)
                    .clicked()
                {
                    preset.apply(tokens);
                    tokens_changed = true;
                }
            }
        });
        ui.separator();
        match list {
            Wallpapers::Ready(wallpapers) if wallpapers.is_empty() => {
                ui.weak(format!(
                    "No wallpapers found. Is {app} installed? You can still use Follow above."
                ));
            }
            Wallpapers::Ready(wallpapers) => {
                ui.weak(format!("{} wallpapers", wallpapers.len()));
                egui::ScrollArea::vertical()
                    .id_salt(app)
                    .max_height(320.0)
                    .auto_shrink([false, true])
                    .show(ui, |ui| {
                        for w in wallpapers.iter() {
                            let on = in_use && current.item == w.item;
                            ui.horizontal(|ui| {
                                if on {
                                    ui.add_enabled(
                                        false,
                                        egui::Button::new("In use").selected(true),
                                    );
                                } else if ui.button("Use").clicked() {
                                    choose = Some(w.item.clone());
                                }
                                ui.label(&w.title);
                                if !w.kind.is_empty() {
                                    ui.weak(&w.kind);
                                }
                            });
                        }
                    });
            }
            _ => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.weak("Reading the wallpaper list…");
                });
                ui.ctx().request_repaint_after(Duration::from_millis(100));
            }
        }

        if look_again {
            *list = Wallpapers::NotRead;
            backdrop.reload(blur);
        }
        if turn_off {
            backdrop.set(Settings::default(), blur);
        }
        if let Some(item) = choose {
            backdrop.set(
                Settings {
                    source,
                    image: String::new(),
                    item,
                    max_size: backdrop.settings.max_size,
                    fit: backdrop.settings.fit,
                },
                blur,
            );
        }
        tokens_changed
    }
}

/// Whole picture or cropped to fill the window.
fn fit_row(ui: &mut Ui, backdrop: &mut Backdrop) {
    ui.horizontal_wrapped(|ui| {
        ui.label("Size");
        for (fit, label, help) in [
            (Fit::Fit, "Fit", "Show the whole picture, centred; the rest of the window shows a darker, stretched copy."),
            (Fit::Fill, "Fill", "Fill the window and crop what sticks out."),
        ] {
            let on = backdrop.settings.fit == fit;
            if ui
                .add(egui::Button::new(label).selected(on))
                .on_hover_text(help)
                .clicked()
                && !on
            {
                backdrop.set_fit(fit);
            }
        }
    });
}

/// What the background is doing: loading, a note, or a problem.
fn background_status(ui: &mut Ui, backdrop: &mut Backdrop, blur: f32) {
    let current = backdrop.settings.max_size;
    let label = |size: u32| match size {
        0 => "Original".to_owned(),
        n => format!("{n} px"),
    };
    ui.horizontal(|ui| {
        ui.label("Resolution");
        let mut chosen = current;
        egui::ComboBox::from_id_salt("backdrop-resolution")
            .selected_text(label(current))
            .show_ui(ui, |ui| {
                for size in crate::backdrop::SIZES {
                    ui.selectable_value(&mut chosen, size, label(size));
                }
            });
        if chosen != current {
            let mut settings = backdrop.settings.clone();
            settings.max_size = chosen;
            backdrop.set(settings, blur);
        }
    });
    ui.weak(
        "Longest side of the picture or video. Higher is sharper but uses more memory, and a \
         video also more CPU. Original is capped at 3840 px for video.",
    );
    ui.horizontal_wrapped(|ui| {
        if backdrop.loading() {
            ui.spinner();
            ui.weak("Loading the picture…");
        } else {
            match &backdrop.status {
                Ok(note) if !note.is_empty() => {
                    ui.weak(note.as_str());
                }
                Ok(_) => {}
                Err(problem) => {
                    ui.colored_label(ui.visuals().warn_fg_color, problem.as_str());
                }
            }
        }
    });
}

/// Every installed theme pack, yours first by name.
fn read_themes(dir: &std::path::Path) -> Vec<Pack> {
    let mut themes: Vec<Pack> = plugins::list(dir)
        .into_iter()
        .flatten()
        .filter(|p| p.kind == Kind::Theme)
        .collect();
    themes.sort_by_key(|p| p.name.to_lowercase());
    themes
}

/// An id for a new theme named `name`: `my-` and the name's letters, made unique.
pub fn new_id(name: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut slug = String::new();
    for c in name.trim().to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            slug.push(c);
        } else if !slug.ends_with('-') && !slug.is_empty() {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    let base = format!("{MINE}{}", if slug.is_empty() { "theme" } else { slug });
    let base: String = base.chars().take(48).collect();
    let mut id = base.clone();
    let mut n = 2;
    while taken(&id) {
        id = format!("{base}-{n}");
        n += 1;
    }
    id
}

/// Make a new theme from the current look. Returns the name it was saved under.
fn save_new(
    dir: &std::path::Path,
    name: &str,
    tokens: &Tokens,
    backdrop: &Backdrop,
) -> Result<String, String> {
    let name = name.trim();
    let id = new_id(name, |id| {
        dir.join(format!("{id}{}", plugins::EXTENSION)).exists()
    });
    write_pack(dir, &id, name, tokens, backdrop)?;
    Ok(name.to_owned())
}

fn write_pack(
    dir: &std::path::Path,
    id: &str,
    name: &str,
    tokens: &Tokens,
    backdrop: &Backdrop,
) -> Result<(), String> {
    let theme: serde_json::Value =
        serde_json::from_str(&tokens.to_file_text()).map_err(|e| e.to_string())?;
    let pack = Pack {
        id: id.to_owned(),
        name: name.to_owned(),
        version: "1.0.0".to_owned(),
        author: String::new(),
        description: String::new(),
        kind: Kind::Theme,
        theme: Some(theme),
        search: None,
        backdrop: Some(backdrop.settings.clone()),
        notes: None,
        windhawk: None,
    };
    let bytes = serde_json::to_vec_pretty(&pack).map_err(|e| e.to_string())?;
    // Check it the same way an installed pack is checked before it is written.
    Pack::parse(&bytes)?;
    let path: PathBuf = dir.join(format!("{id}{}", plugins::EXTENSION));
    plugins::write_file(&path, &bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_valid_and_distinct() {
        for preset in &PRESETS {
            let mut tokens = Tokens::default();
            preset.apply(&mut tokens);
            assert!(preset.is_on(&tokens));
            Tokens::from_json(&tokens.to_file_text()).unwrap();
            let others = PRESETS.iter().filter(|p| p.is_on(&tokens)).count();
            assert_eq!(others, 1, "{} looks like another preset", preset.name);
        }
    }

    #[test]
    fn ids_are_plain_and_unique() {
        assert_eq!(new_id("Night Owl!", |_| false), "my-night-owl");
        assert_eq!(new_id("  ", |_| false), "my-theme");
        let taken = |id: &str| id == "my-a" || id == "my-a-2";
        assert_eq!(new_id("A", taken), "my-a-3");
        assert!(plugins::valid_id(&new_id("Ünï cödé ☃ x", |_| false)));
    }

    #[test]
    fn a_saved_theme_loads_back_the_same() {
        let dir = std::env::temp_dir().join(format!("themes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut tokens = Tokens::default();
        tokens
            .set(
                "color.accent",
                crate::theme::tokens::TokenValue::Color(crate::theme::tokens::Color::rgba(
                    1, 2, 3, 255,
                )),
            )
            .unwrap();
        let (b, _) = (Backdrop::new(|| {}), ());
        for i in 0..30 {
            save_new(&dir, "Same name", &tokens, &b).unwrap();
            let _ = i;
        }
        let themes = read_themes(&dir);
        assert_eq!(themes.len(), 30, "no limit, and none overwrite another");
        let back = Tokens::from_json(&themes[0].theme_text().unwrap()).unwrap();
        assert_eq!(back, tokens);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

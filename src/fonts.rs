//! Fonts: your own font file, text colour, text background and text size. This is kept
//! apart from the UI themes (colours, sizes and corners of the tabs and toolbar), so you
//! can change the look of the text without touching the theme, and the other way round.
//!
//! The current choice lives in `settings/fonts.json` (or the file in the
//! `CUSTOM_BROWSER_FONTS` environment variable):
//!
//! ```json
//! { "file": "C:\\Windows\\Fonts\\georgia.ttf", "text_color": "#e6e1cf",
//!   "text_background": "#1d2021", "scale": 1.1 }
//! ```
//!
//! Every field is optional. Named sets of these choices (as many as you like) are saved as
//! `settings/fonts/<name>.json` and shown in the Fonts tab of the theme panel.
//!
//! What each part changes: `file` is the font of the browser's own text (the built-in font
//! stays as a fallback for symbols); `text_color` is the colour of text in the tabs, toolbar
//! and panels; `text_background` is the colour behind text you type (address bar and text
//! boxes); `scale` multiplies the size of the browser's text. Web pages are not touched.
//!
//! The font file is read once when chosen (at most [`MAX_FONT_BYTES`]) and handed to egui,
//! which keeps one copy in memory; nothing else runs.

use std::path::{Path, PathBuf};
use std::sync::RwLock;

use egui::{Color32, FontData, FontDefinitions, FontFamily, Ui};
use serde::{Deserialize, Serialize};

use crate::theme::tokens::Color;

/// Environment variable that points at a different fonts settings file.
pub const PATH_ENV: &str = "CUSTOM_BROWSER_FONTS";
/// Largest font file accepted. Fonts with thousands of symbols (Chinese, Japanese) are big,
/// and all of the file stays in memory while it is the browser's font.
pub const MAX_FONT_BYTES: u64 = 24 * 1024 * 1024;
/// Smallest and largest text size multiplier.
pub const SCALE: std::ops::RangeInclusive<f32> = 0.7..=1.6;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Look {
    /// A `.ttf`, `.otf` or `.ttc` font file; empty keeps the built-in font.
    pub file: String,
    /// A colour like `#e6e1cf`; empty keeps the theme's text colours.
    pub text_color: String,
    /// A colour like `#1d2021` behind typed text; empty keeps the theme's.
    pub text_background: String,
    /// Text size multiplier, 1.0 is normal.
    pub scale: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            file: String::new(),
            text_color: String::new(),
            text_background: String::new(),
            scale: 1.0,
        }
    }
}

impl Look {
    pub fn parse(text: &str) -> Result<Self, String> {
        let look: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        look.check()?;
        Ok(look)
    }

    fn check(&self) -> Result<(), String> {
        for (name, value) in [
            ("text_color", &self.text_color),
            ("text_background", &self.text_background),
        ] {
            if !value.trim().is_empty() {
                Color::parse(value.trim()).map_err(|e| format!("{name}: {e}"))?;
            }
        }
        if !SCALE.contains(&self.scale) {
            return Err(format!(
                "scale must be between {} and {}",
                SCALE.start(),
                SCALE.end()
            ));
        }
        Ok(())
    }

    pub fn to_file_text(&self) -> String {
        serde_json::to_string_pretty(self).expect("look always serialises") + "\n"
    }

    pub fn text_color32(&self) -> Option<Color32> {
        Color::parse(self.text_color.trim()).ok().map(Color32::from)
    }

    pub fn background32(&self) -> Option<Color32> {
        Color::parse(self.text_background.trim())
            .ok()
            .map(Color32::from)
    }
}

/// The fonts settings file.
pub fn settings_path() -> PathBuf {
    std::env::var_os(PATH_ENV)
        .map(PathBuf::from)
        .unwrap_or_else(|| crate::search::settings_path().with_file_name("fonts.json"))
}

/// The folder of saved font sets, next to the settings file.
pub fn sets_dir() -> PathBuf {
    settings_path().with_extension("")
}

static CURRENT: RwLock<Option<Look>> = RwLock::new(None);

/// The look in use now.
pub fn current() -> Look {
    CURRENT
        .read()
        .ok()
        .and_then(|l| l.clone())
        .unwrap_or_default()
}

/// The text colour that replaces the theme's, if one is set. Used by the tabs, which paint
/// their own text.
pub fn text_override() -> Option<Color32> {
    current().text_color32()
}

/// Read the settings file at startup. A missing file means the defaults; a broken one is
/// reported and ignored.
pub fn load_startup() -> Look {
    let path = settings_path();
    let look = match std::fs::read_to_string(&path) {
        Ok(text) => Look::parse(&text).unwrap_or_else(|e| {
            eprintln!("fonts: {}: {e}", path.display());
            Look::default()
        }),
        Err(_) => Look::default(),
    };
    *CURRENT.write().unwrap() = Some(look.clone());
    look
}

/// Change the style for the current look: text size, text colour and typed-text background.
pub fn apply_to_style(style: &mut egui::Style) {
    let look = current();
    if (look.scale - 1.0).abs() > f32::EPSILON {
        for font in style.text_styles.values_mut() {
            font.size *= look.scale;
        }
    }
    if let Some(color) = look.text_color32() {
        style.visuals.override_text_color = Some(color);
    }
    if let Some(color) = look.background32() {
        style.visuals.extreme_bg_color = color;
    }
}

/// Give egui the chosen font file (or the built-in fonts again when none).
pub fn install_font(ctx: &egui::Context, file: &str) -> Result<(), String> {
    let mut fonts = FontDefinitions::default();
    let file = file.trim().trim_matches('"');
    if !file.is_empty() {
        let path = Path::new(file);
        let size = std::fs::metadata(path)
            .map_err(|e| format!("cannot read {file}: {e}"))?
            .len();
        if size > MAX_FONT_BYTES {
            return Err(format!(
                "{file} is {} MB; fonts over {} MB are refused to keep memory use low",
                size / (1024 * 1024),
                MAX_FONT_BYTES / (1024 * 1024)
            ));
        }
        let bytes = std::fs::read(path).map_err(|e| format!("cannot read {file}: {e}"))?;
        // Check the file really is a font before egui tries to use it (egui panics on junk).
        ttf_ok(&bytes).map_err(|e| format!("{file} is not a usable font: {e}"))?;
        fonts.font_data.insert(
            "custom-ui".to_owned(),
            std::sync::Arc::new(FontData::from_owned(bytes)),
        );
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "custom-ui".to_owned());
    }
    ctx.set_fonts(fonts);
    Ok(())
}

/// Whether `bytes` start like a font file.
fn ttf_ok(bytes: &[u8]) -> Result<(), String> {
    // The magic numbers of TrueType, OpenType, collections and the old Mac format.
    match bytes.get(..4) {
        Some([0, 1, 0, 0] | b"OTTO" | b"true" | b"ttcf") => Ok(()),
        _ => Err("it should be a .ttf, .otf or .ttc file".to_owned()),
    }
}

/// Make `look` the current one: remember it, save it, and restyle the window. `tokens` are
/// the theme's tokens, which the style is rebuilt from.
pub fn set(ctx: &egui::Context, tokens: &crate::theme::Tokens, look: Look) -> Result<(), String> {
    look.check()?;
    let old = current();
    if look.file != old.file {
        install_font(ctx, &look.file)?;
    }
    *CURRENT.write().unwrap() = Some(look.clone());
    crate::theme::egui_style::apply(ctx, tokens);
    let path = settings_path();
    if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).map_err(|e| format!("cannot save {}: {e}", path.display()))?;
    }
    std::fs::write(&path, look.to_file_text())
        .map_err(|e| format!("cannot save {}: {e}", path.display()))
}

/// Install the startup look's font into a fresh window. Call once after creating the
/// egui context.
pub fn install_startup(ctx: &egui::Context, look: &Look) {
    if let Err(e) = install_font(ctx, &look.file) {
        eprintln!("fonts: {e}");
    }
}

/// A saved set of font choices.
#[derive(Debug, Clone)]
pub struct Set {
    pub id: String,
    pub name: String,
    pub look: Look,
}

#[derive(Serialize, Deserialize)]
struct SetFile {
    name: String,
    #[serde(flatten)]
    look: Look,
}

pub fn list_sets(dir: &Path) -> Vec<Set> {
    let mut sets: Vec<Set> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let id = path
                .file_name()?
                .to_str()?
                .strip_suffix(".json")?
                .to_owned();
            let file: SetFile = serde_json::from_slice(&std::fs::read(&path).ok()?).ok()?;
            file.look.check().ok()?;
            Some(Set {
                id,
                name: file.name,
                look: file.look,
            })
        })
        .collect();
    sets.sort_by_key(|s| s.name.to_lowercase());
    sets
}

pub fn save_set(
    dir: &Path,
    name: &str,
    look: &Look,
    replace: Option<&str>,
) -> Result<String, String> {
    look.check()?;
    let id = match replace {
        Some(id) => id.to_owned(),
        None => {
            let taken = |id: &str| {
                let id = id.replacen(crate::themes::MINE, "font-", 1);
                dir.join(format!("{id}.json")).exists()
            };
            crate::themes::new_id(name, taken).replacen(crate::themes::MINE, "font-", 1)
        }
    };
    std::fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
    let text = serde_json::to_string_pretty(&SetFile {
        name: name.to_owned(),
        look: look.clone(),
    })
    .map_err(|e| e.to_string())?;
    std::fs::write(dir.join(format!("{id}.json")), text + "\n")
        .map_err(|e| format!("cannot save the font set: {e}"))?;
    Ok(id)
}

pub fn delete_set(dir: &Path, id: &str) -> Result<(), String> {
    if id.contains(['/', '\\', '.']) {
        return Err("bad font set name".to_owned());
    }
    std::fs::remove_file(dir.join(format!("{id}.json"))).map_err(|e| e.to_string())
}

/// What the Fonts tab remembers.
#[derive(Default)]
pub struct FontsTab {
    name: String,
    sets: Option<Vec<Set>>,
    confirm_delete: Option<String>,
    message: Option<Result<String, String>>,
    /// Colour fields being typed, until they are valid.
    draft: Option<Look>,
}

impl FontsTab {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    pub fn show(&mut self, ui: &mut Ui, tokens: &crate::theme::Tokens) {
        let dir = sets_dir();
        if self.sets.is_none() {
            self.sets = Some(list_sets(&dir));
        }
        let mut look = self.draft.clone().unwrap_or_else(current);
        let mut apply = false;

        ui.weak(
            "Fonts are separate from the UI themes: change them here without touching your \
             theme. They apply to the browser's own text, not to web pages.",
        );
        ui.add_space(4.0);
        egui::Grid::new("fonts-grid")
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                ui.label("Font file");
                let edit = ui.add(
                    egui::TextEdit::singleline(&mut look.file)
                        .hint_text(r"C:\Windows\Fonts\georgia.ttf")
                        .desired_width(220.0),
                );
                if edit.lost_focus() && edit.changed() {
                    apply = true;
                }
                if edit.changed() {
                    self.draft = Some(look.clone());
                }
                ui.end_row();

                ui.label("Text colour");
                apply |= colour_field(ui, &mut look.text_color);
                ui.end_row();

                ui.label("Text background");
                apply |= colour_field(ui, &mut look.text_background);
                ui.end_row();

                ui.label("Text size");
                apply |= ui
                    .add(egui::Slider::new(&mut look.scale, SCALE).fixed_decimals(2))
                    .changed();
                ui.end_row();
            });
        ui.weak(
            "Leave a colour empty to keep the theme's. The background is the colour behind \
             text you type (address bar, text boxes). Fonts over 24 MB are refused.",
        );
        if ui.button("Back to the built-in look").clicked() {
            look = Look::default();
            apply = true;
        }
        if apply {
            match set(ui.ctx(), tokens, look.clone()) {
                Ok(()) => {
                    self.draft = None;
                    self.message = Some(Ok("Applied.".to_owned()));
                }
                Err(e) => {
                    self.draft = Some(look);
                    self.message = Some(Err(e));
                }
            }
        }
        if let Some(message) = &self.message {
            match message {
                Ok(text) => ui.weak(text.as_str()),
                Err(text) => ui.colored_label(ui.visuals().warn_fg_color, text.as_str()),
            };
        }

        ui.separator();
        ui.label(egui::RichText::new("Font sets").strong());
        ui.weak("Save these choices under a name, and switch between as many sets as you like.");
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.name)
                    .hint_text("Name, like \"Reading\"")
                    .desired_width(160.0),
            );
            if ui
                .add_enabled(
                    !self.name.trim().is_empty(),
                    egui::Button::new("Save as new set"),
                )
                .clicked()
            {
                self.message = Some(save_set(&dir, self.name.trim(), &current(), None).map(|_| {
                    self.name.clear();
                    "Saved.".to_owned()
                }));
                self.sets = None;
            }
        });
        let sets = self.sets.clone().unwrap_or_default();
        let mut use_set = None;
        let mut delete = None;
        for s in &sets {
            ui.horizontal_wrapped(|ui| {
                ui.label(&s.name);
                if s.look == current() {
                    ui.add_enabled(false, egui::Button::new("In use").selected(true));
                } else if ui.button("Use").clicked() {
                    use_set = Some(s.clone());
                }
                if ui
                    .button("Update")
                    .on_hover_text("Replace this set with the choices above")
                    .clicked()
                {
                    let _ = save_set(&dir, &s.name, &current(), Some(&s.id));
                    self.sets = None;
                }
                let sure = self.confirm_delete.as_deref() == Some(s.id.as_str());
                if ui
                    .button(if sure { "Really delete?" } else { "Delete" })
                    .clicked()
                {
                    delete = Some(s.id.clone());
                }
            });
        }
        if let Some(s) = use_set {
            self.message = Some(
                set(ui.ctx(), tokens, s.look.clone()).map(|()| format!("\"{}\" is on.", s.name)),
            );
            self.draft = None;
        }
        if let Some(id) = delete {
            if self.confirm_delete.as_deref() == Some(&id) {
                self.confirm_delete = None;
                let _ = delete_set(&dir, &id);
                self.sets = None;
            } else {
                self.confirm_delete = Some(id);
            }
        }
    }
}

/// A colour swatch plus hex text; empty text means "none". Returns true when it changed to
/// something valid.
fn colour_field(ui: &mut Ui, value: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let parsed = Color::parse(value.trim()).ok();
        let mut rgba = parsed.map_or([128, 128, 128, 255], |c| [c.r, c.g, c.b, c.a]);
        if ui.color_edit_button_srgba_unmultiplied(&mut rgba).changed() {
            let [r, g, b, a] = rgba;
            *value = Color::rgba(r, g, b, a).to_string();
            changed = true;
        }
        let edit = ui.add(
            egui::TextEdit::singleline(value)
                .hint_text("theme's")
                .desired_width(90.0),
        );
        if edit.changed() && (value.trim().is_empty() || Color::parse(value.trim()).is_ok()) {
            changed = true;
        }
        if !value.trim().is_empty() && ui.small_button("✕").on_hover_text("Clear").clicked() {
            value.clear();
            changed = true;
        }
    });
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_round_trips_and_is_checked() {
        let look = Look {
            file: "x.ttf".into(),
            text_color: "#ffffff".into(),
            text_background: String::new(),
            scale: 1.2,
        };
        assert_eq!(Look::parse(&look.to_file_text()).unwrap(), look);
        assert!(Look::parse(r##"{"text_color":"nope"}"##).is_err());
        assert!(Look::parse(r#"{"scale":5}"#).is_err());
        assert!(Look::parse(r#"{"bogus":1}"#).is_err());
        assert_eq!(Look::parse("{}").unwrap(), Look::default());
    }

    #[test]
    fn font_sets_are_unlimited_and_deletable() {
        let dir = std::env::temp_dir().join(format!("fontsets-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for _ in 0..25 {
            save_set(&dir, "Reading", &Look::default(), None).unwrap();
        }
        let sets = list_sets(&dir);
        assert_eq!(sets.len(), 25);
        delete_set(&dir, &sets[0].id).unwrap();
        assert_eq!(list_sets(&dir).len(), 24);
        assert!(delete_set(&dir, "../x").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn junk_is_not_a_font() {
        assert!(ttf_ok(b"hello world").is_err());
        assert!(ttf_ok(&[0, 1, 0, 0, 9]).is_ok());
    }
}

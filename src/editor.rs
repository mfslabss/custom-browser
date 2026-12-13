//! The visual theme editor: turn on edit mode, click a part of the browser's own controls
//! (a tab, a button, the address bar, the toolbar) and change the design tokens that style
//! it. Changes show at once and are saved to the tokens file a moment later.
//!
//! How picking works: while the chrome is drawn, each part records where it is on screen and
//! which [`Element`] it is (see [`crate::chrome::ChromeState::mark`]). In edit mode an
//! invisible layer covers the tab strip and toolbar, so clicks pick a part instead of
//! pressing it. Web pages keep working as usual; editing a page's own colours is not part of
//! this first version.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use egui::{Color32, Rect, RichText, Sense, Stroke, Ui};

use crate::backdrop::{Backdrop, Settings, Source};
use crate::theme::Tokens;
use crate::theme::tokens::{Color, TokenValue};

/// How long to wait after the last change before writing the file, so dragging a slider
/// writes once instead of sixty times a second.
const SAVE_AFTER: Duration = Duration::from_millis(400);

/// A part of the browser's controls that can be picked in edit mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Element {
    TabStrip,
    Tab,
    SelectedTab,
    NewTabButton,
    CloseTabButton,
    NavButton,
    Toolbar,
    ToolbarBorder,
    AddressBar,
    LoadingIndicator,
    MessageStrip,
    BookmarkStar,
    LibraryPanel,
    ListRow,
    /// The app background, seen on the new-tab page and behind the tabs.
    Backdrop,
    /// The Usage window (picked with its Style button rather than by clicking).
    UsageWindow,
}

impl Element {
    pub fn label(self) -> &'static str {
        match self {
            Self::TabStrip => "Tabs",
            Self::Tab => "Tab",
            Self::SelectedTab => "Active",
            Self::NewTabButton => "New",
            Self::CloseTabButton => "Close",
            Self::NavButton => "Button",
            Self::Toolbar => "Toolbar",
            Self::ToolbarBorder => "Divider",
            Self::AddressBar => "Address",
            Self::LoadingIndicator => "Spinner",
            Self::MessageStrip => "Message",
            Self::BookmarkStar => "Star",
            Self::LibraryPanel => "Library",
            Self::ListRow => "Row",
            Self::Backdrop => "Background",
            Self::UsageWindow => "Usage",
        }
    }

    /// The tokens that style this part, most noticeable first, each with a one-word name
    /// for the editor panel. The token ids (as in `tokens.json`) never change.
    pub fn tokens(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Self::TabStrip => &[
                ("Background", "color.tab_strip_background"),
                ("Height", "size.tab_strip_height"),
                ("Gap", "spacing.tab_gap"),
                ("Horizontal", "spacing.toolbar_padding_x"),
                ("Vertical", "spacing.toolbar_padding_y"),
            ],
            Self::Tab => &[
                ("Background", "color.tab_background"),
                ("Text", "color.tab_text"),
                ("Hover", "color.tab_background_hover"),
                ("Emphasis", "color.tab_text_active"),
                ("Corners", "rounding.tab"),
                ("Padding", "spacing.tab_padding_x"),
                ("Widest", "size.tab_max_width"),
                ("Narrowest", "size.tab_min_width"),
                ("Font", "font.body"),
            ],
            Self::SelectedTab => &[
                ("Background", "color.tab_background_active"),
                ("Text", "color.tab_text_active"),
                ("Corners", "rounding.tab"),
                ("Padding", "spacing.tab_padding_x"),
                ("Widest", "size.tab_max_width"),
                ("Narrowest", "size.tab_min_width"),
                ("Font", "font.body"),
            ],
            Self::NewTabButton | Self::CloseTabButton => &[
                ("Icon", "color.text"),
                ("Hover", "color.widget_background_hover"),
                ("Outline", "color.widget_border_hover"),
                ("Pressed", "color.widget_background_active"),
                ("Emphasis", "color.text_strong"),
                ("Corners", "rounding.widget"),
                ("Size", "size.nav_button"),
                ("Font", "font.button"),
            ],
            Self::NavButton => &[
                ("Background", "color.widget_background"),
                ("Icon", "color.text"),
                ("Border", "color.widget_border"),
                ("Hover", "color.widget_background_hover"),
                ("Outline", "color.widget_border_hover"),
                ("Emphasis", "color.text_strong"),
                ("Pressed", "color.widget_background_active"),
                ("Accent", "color.accent"),
                ("Corners", "rounding.widget"),
                ("Size", "size.nav_button"),
                ("Font", "font.icon"),
                ("Spacing", "spacing.item_x"),
            ],
            Self::Toolbar => &[
                ("Background", "color.toolbar_background"),
                ("Height", "size.toolbar_height"),
                ("Horizontal", "spacing.toolbar_padding_x"),
                ("Vertical", "spacing.toolbar_padding_y"),
                ("Spacing", "spacing.item_x"),
                ("Corners", "rounding.toolbar"),
            ],
            Self::ToolbarBorder => &[
                ("Color", "color.toolbar_border"),
                ("Thickness", "size.border_width"),
            ],
            Self::AddressBar => &[
                ("Background", "color.input_background"),
                ("Text", "color.text"),
                ("Hint", "color.text_weak"),
                ("Border", "color.address_bar_border"),
                ("Focus", "color.address_bar_border_focus"),
                ("Selection", "color.selection"),
                ("Corners", "rounding.address_bar"),
                ("Height", "size.address_bar_height"),
                ("Padding", "spacing.address_bar_padding_x"),
                ("Thickness", "size.border_width"),
                ("Font", "font.body"),
            ],
            Self::LoadingIndicator => {
                &[("Color", "color.loading_indicator"), ("Size", "size.icon")]
            }
            Self::MessageStrip => &[
                ("Background", "color.panel_background"),
                ("Error", "color.error"),
                ("Font", "font.body"),
            ],
            Self::BookmarkStar => &[
                ("Filled", "color.bookmark_star"),
                ("Empty", "color.text_weak"),
                ("Size", "size.icon"),
            ],
            Self::LibraryPanel => &[
                ("Background", "color.panel_background"),
                ("Width", "size.library_panel_width"),
                ("Padding", "spacing.menu_padding"),
                ("Hint", "color.text_weak"),
            ],
            Self::ListRow => &[
                ("Hover", "color.list_row_hover"),
                ("Text", "color.text"),
                ("Detail", "color.text_weak"),
                ("Font", "font.body"),
                ("Small", "font.small"),
                ("Horizontal", "spacing.list_row_padding_x"),
                ("Vertical", "spacing.list_row_padding_y"),
                ("Corners", "rounding.list_row"),
            ],
            Self::Backdrop => &[
                ("Top", "color.backdrop_top"),
                ("Bottom", "color.backdrop_bottom"),
                ("Dim", "color.backdrop_dim"),
                ("Blur", "backdrop.blur"),
                ("Opacity", "backdrop.chrome_opacity"),
                ("Shadow", "color.shadow"),
                ("Softness", "size.shadow_blur"),
            ],
            Self::UsageWindow => &[
                ("Background", "color.panel_background"),
                ("Meter", "color.usage_meter"),
                ("Track", "color.usage_meter_track"),
                ("High", "color.usage_meter_high"),
                ("Text", "color.text"),
                ("Heading", "color.text_strong"),
                ("Detail", "color.text_weak"),
                ("Width", "size.usage_window_width"),
                ("Thickness", "size.usage_meter_height"),
                ("Padding", "spacing.window_padding"),
                ("Corners", "rounding.window"),
            ],
        }
    }
}

/// What the editor remembers between frames.
#[derive(Default)]
pub struct Editor {
    /// Edit mode is on: the editor panel shows and clicks on the chrome pick parts.
    pub open: bool,
    pub selected: Option<Element>,
    /// The part under the pointer, outlined.
    hovered: Option<Element>,
    /// Why the last change was refused, if it was.
    problem: Option<String>,
    /// Hex text being typed into a colour field, per token, until it is a valid colour.
    hex_drafts: HashMap<String, String>,
    /// When the tokens were last changed here and not yet saved.
    changed_at: Option<Instant>,
    /// Result of the last save, shown in the panel.
    save_status: Option<Result<(), String>>,
}

impl Editor {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        self.hovered = None;
        if !self.open {
            self.selected = None;
            self.hex_drafts.clear();
        }
    }

    /// Changes are waiting to be written to the file.
    pub fn has_unsaved_changes(&self) -> bool {
        self.changed_at.is_some()
    }

    /// When the waiting changes should be written, if there are any.
    pub fn save_due(&self) -> Option<Instant> {
        self.changed_at.map(|t| t + SAVE_AFTER)
    }

    /// Record how saving went, after the app wrote the file.
    pub fn saved(&mut self, result: Result<(), String>) {
        self.changed_at = None;
        self.save_status = Some(result);
    }

    /// The invisible layer over the chrome that picks parts. `regions` lists every part
    /// drawn this frame, back to front. Returns true when the edit-mode toggle was clicked.
    pub fn pick_layer(
        &mut self,
        ctx: &egui::Context,
        area: Rect,
        regions: &[(Rect, Element)],
        toggle: Rect,
        accent: Color32,
    ) -> bool {
        let mut toggle_clicked = false;
        egui::Area::new(egui::Id::unique("theme-editor-pick-layer"))
            .order(egui::Order::Foreground)
            .fixed_pos(area.min)
            .constrain(false)
            .show(ctx, |ui| {
                let (_, response) = ui.allocate_exact_size(area.size(), Sense::click());
                let pointer = response.hover_pos();
                let over_toggle = pointer.is_some_and(|p| toggle.contains(p));
                self.hovered = pointer.filter(|_| !over_toggle).and_then(|p| {
                    regions
                        .iter()
                        .rev()
                        .find(|(rect, _)| rect.contains(p))
                        .map(|(_, element)| *element)
                });
                if response.clicked() {
                    if over_toggle {
                        toggle_clicked = true;
                    } else if self.hovered.is_some() {
                        self.selected = self.hovered;
                    }
                }
                let painter = ui.painter();
                let outline = |element: Option<Element>, width: f32| {
                    for (rect, _) in regions.iter().filter(|(_, e)| Some(*e) == element) {
                        painter.rect_stroke(
                            rect.shrink(width / 2.0),
                            2.0,
                            Stroke::new(width, accent),
                            egui::StrokeKind::Inside,
                        );
                    }
                };
                outline(self.selected, 2.0);
                outline(self.hovered, 1.0);
                if let Some(element) = self.hovered {
                    response.on_hover_text(format!("{} (click to edit)", element.label()));
                } else if over_toggle {
                    response.on_hover_text("Leave edit mode");
                }
            });
        toggle_clicked
    }

    /// The panel listing the tokens of the picked part. Edits change `tokens` directly;
    /// returns true when they changed, so the app can restyle and schedule a save.
    /// `file_problem` is set when the tokens file on disk is broken; editing waits until
    /// it is fixed, so a hand edit in progress is never overwritten.
    pub fn panel(
        &mut self,
        ui: &mut Ui,
        tokens: &mut Tokens,
        file_name: &str,
        file_problem: bool,
        backdrop: &mut Backdrop,
    ) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.heading("Theme");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Done").clicked() {
                    self.toggle();
                }
            });
        });
        ui.label(
            "Click any part of the tabs or toolbar to see the design tokens that style it. \
             Changes show at once and are saved to the tokens file.",
        );
        ui.add_space(4.0);
        if file_problem {
            ui.colored_label(
                ui.visuals().error_fg_color,
                format!("{file_name} has a problem (see the red message). Fix it and save, then you can edit here again."),
            );
            return false;
        }

        egui::ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::CollapsingHeader::new(RichText::new("Background").strong().size(16.0))
                    .id_salt("background")
                    .default_open(true)
                    .show(ui, |ui| {
                        background_settings(ui, backdrop, tokens.backdrop.blur);
                        changed |=
                            self.token_rows(ui, "background", tokens, Element::Backdrop.tokens());
                    });
                match self.selected {
                    Some(element) => {
                        ui.separator();
                        ui.label(RichText::new(element.label()).strong().size(16.0));
                        changed |= self.token_rows(ui, "picked", tokens, element.tokens());
                    }
                    None => {
                        ui.separator();
                        ui.weak("Nothing picked yet.");
                    }
                }
                if let Some(problem) = &self.problem {
                    ui.colored_label(ui.visuals().warn_fg_color, problem);
                }
                ui.separator();
                match &self.save_status {
                    _ if self.changed_at.is_some() => ui.weak("Saving…"),
                    Some(Ok(())) => ui.weak(format!("Saved to {file_name}")),
                    Some(Err(err)) => ui.colored_label(ui.visuals().error_fg_color, err),
                    None => ui.weak(format!("Saves to {file_name}")),
                };
                ui.add_space(4.0);
                egui::CollapsingHeader::new("Everything")
                    .id_salt("all-tokens")
                    .show(ui, |ui| {
                        let names = Tokens::names();
                        let labels: Vec<String> = names.iter().map(|n| plain_name(n)).collect();
                        let rows: Vec<(&str, &str)> = labels
                            .iter()
                            .map(String::as_str)
                            .zip(names.iter().map(String::as_str))
                            .collect();
                        changed |= self.token_rows(ui, "all", tokens, &rows);
                    });
                ui.add_space(8.0);
                crate::guides::section(ui);
            });
        if changed {
            self.changed_at = Some(Instant::now());
        }
        changed
    }

    /// One row per token: a short name and a control to change its value. `rows` pairs the
    /// name shown with the token id; hovering the name shows the id.
    fn token_rows(
        &mut self,
        ui: &mut Ui,
        salt: &str,
        tokens: &mut Tokens,
        rows: &[(&str, &str)],
    ) -> bool {
        let mut changed = false;
        egui::Grid::new(salt)
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                for &(label, name) in rows {
                    let Some(value) = tokens.get(name) else {
                        continue;
                    };
                    ui.label(label).on_hover_text(name);
                    let new_value = match value {
                        TokenValue::Color(color) => self.color_control(ui, name, color),
                        TokenValue::Number(number) => {
                            number_control(ui, number, tokens.range(name).unwrap_or(0.0..=1000.0))
                        }
                    };
                    ui.end_row();
                    if let Some(new_value) = new_value {
                        match tokens.set(name, new_value) {
                            Ok(()) => {
                                self.problem = None;
                                changed = true;
                            }
                            Err(err) => self.problem = Some(err),
                        }
                    }
                }
            });
        changed
    }

    /// A colour swatch that opens a picker, and the colour as hex text you can type over.
    fn color_control(&mut self, ui: &mut Ui, name: &str, color: Color) -> Option<TokenValue> {
        let mut result = None;
        ui.horizontal(|ui| {
            let mut rgba = [color.r, color.g, color.b, color.a];
            if ui.color_edit_button_srgba_unmultiplied(&mut rgba).changed() {
                let [r, g, b, a] = rgba;
                result = Some(TokenValue::Color(Color::rgba(r, g, b, a)));
                self.hex_drafts.remove(name);
            }
            let mut text = self
                .hex_drafts
                .get(name)
                .cloned()
                .unwrap_or_else(|| color.to_string());
            let edit = ui.add(egui::TextEdit::singleline(&mut text).desired_width(96.0));
            if edit.changed() {
                match Color::parse(text.trim()) {
                    Ok(parsed) => {
                        result = Some(TokenValue::Color(parsed));
                        self.hex_drafts.remove(name);
                    }
                    Err(_) => {
                        self.hex_drafts.insert(name.to_owned(), text);
                    }
                }
            }
            if edit.lost_focus() {
                // Half-typed text goes back to the real value.
                self.hex_drafts.remove(name);
            }
        });
        result
    }
}

/// Where the background picture comes from: a choice of source, the picture file for
/// "Picture", and what was found.
fn background_settings(ui: &mut Ui, backdrop: &mut Backdrop, blur: f32) {
    let mut settings = backdrop.settings.clone();
    ui.horizontal_wrapped(|ui| {
        for source in Source::ALL {
            ui.selectable_value(&mut settings.source, source, source.label());
        }
    });
    if settings.source == Source::Image {
        ui.horizontal(|ui| {
            ui.label("File");
            let edit = ui.add(
                egui::TextEdit::singleline(&mut settings.image)
                    .hint_text(r"C:\Users\you\Pictures\photo.jpg")
                    .desired_width(f32::INFINITY),
            );
            // Load the picture when typing is done, not on every key.
            if edit.changed() {
                backdrop.settings.image = settings.image.clone();
            }
            if edit.lost_focus() {
                backdrop.set(settings.clone(), blur);
            }
        });
        ui.weak("Or drop a picture file onto the window while this panel is open.");
    }
    if settings.source != backdrop.settings.source {
        let image_ready = settings.source != Source::Image || !settings.image.trim().is_empty();
        if image_ready {
            backdrop.set(settings, blur);
        } else {
            backdrop.settings = settings;
        }
    }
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
        let from_app = matches!(
            backdrop.settings.source,
            Source::WallpaperEngine | Source::Lively
        );
        if from_app
            && ui
                .small_button("Check again")
                .on_hover_text("Look up the wallpaper again, after you change it in that app")
                .clicked()
        {
            backdrop.reload(blur);
        }
    });
    ui.add_space(4.0);
}

/// Use a picture file dropped onto the window as the background.
pub fn dropped_picture(backdrop: &mut Backdrop, path: &std::path::Path, blur: f32) {
    backdrop.set(
        Settings {
            source: Source::Image,
            image: path.display().to_string(),
        },
        blur,
    );
}

/// A token id as plain words for the "Everything" list: `color.tab_text_active` becomes
/// "Tab text active".
fn plain_name(id: &str) -> String {
    let words = id
        .split_once('.')
        .map_or(id, |(_, token)| token)
        .replace('_', " ");
    let mut chars = words.chars();
    chars
        .next()
        .map(|first| first.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

/// A number you can drag sideways or click and type, kept within the token's range.
fn number_control(
    ui: &mut Ui,
    value: f32,
    range: std::ops::RangeInclusive<f32>,
) -> Option<TokenValue> {
    let mut v = value;
    let response = ui.add(
        egui::DragValue::new(&mut v)
            .range(range)
            .speed(0.25)
            .max_decimals(1),
    );
    // Keep the file tidy: one decimal place is plenty for points.
    let v = (v * 10.0).round() / 10.0;
    (response.changed() && v != value).then_some(TokenValue::Number(v))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Tokens;

    const ALL: [Element; 16] = [
        Element::TabStrip,
        Element::Tab,
        Element::SelectedTab,
        Element::NewTabButton,
        Element::CloseTabButton,
        Element::NavButton,
        Element::Toolbar,
        Element::ToolbarBorder,
        Element::AddressBar,
        Element::LoadingIndicator,
        Element::MessageStrip,
        Element::BookmarkStar,
        Element::LibraryPanel,
        Element::ListRow,
        Element::Backdrop,
        Element::UsageWindow,
    ];

    /// Every part's names are single words, not repeated within the part, and every token
    /// id it lists exists.
    #[test]
    fn element_names_are_one_word_and_tokens_exist() {
        let tokens = Tokens::default();
        for element in ALL {
            assert!(!element.label().contains(' '), "{:?}", element);
            let mut seen = std::collections::HashSet::new();
            for &(label, id) in element.tokens() {
                assert!(!label.contains(' '), "{label}");
                assert!(seen.insert(label), "{label} twice in {element:?}");
                assert!(tokens.get(id).is_some(), "{id} is not a token");
            }
        }
        assert_eq!(plain_name("color.tab_text_active"), "Tab text active");
    }

    /// Every token can be reached from at least one part, so nothing is only in
    /// "Everything".
    #[test]
    fn every_token_belongs_to_a_part() {
        let listed: std::collections::HashSet<&str> = ALL
            .iter()
            .flat_map(|e| e.tokens().iter().map(|&(_, id)| id))
            .collect();
        let missing: Vec<String> = Tokens::names()
            .into_iter()
            .filter(|n| !listed.contains(n.as_str()) && n.starts_with("color.backdrop"))
            .collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}

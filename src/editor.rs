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
}

impl Element {
    pub fn label(self) -> &'static str {
        match self {
            Self::TabStrip => "Tab strip",
            Self::Tab => "Tab",
            Self::SelectedTab => "Selected tab",
            Self::NewTabButton => "New tab button",
            Self::CloseTabButton => "Close tab button",
            Self::NavButton => "Toolbar button",
            Self::Toolbar => "Toolbar",
            Self::ToolbarBorder => "Line under the toolbar",
            Self::AddressBar => "Address bar",
            Self::LoadingIndicator => "Loading spinner",
            Self::MessageStrip => "Message strip",
            Self::BookmarkStar => "Bookmark star",
            Self::LibraryPanel => "Bookmarks and history panel",
            Self::ListRow => "Bookmark or history row",
        }
    }

    /// The tokens that style this part, most noticeable first.
    pub fn tokens(self) -> &'static [&'static str] {
        match self {
            Self::TabStrip => &[
                "color.tab_strip_background",
                "size.tab_strip_height",
                "spacing.tab_gap",
                "spacing.toolbar_padding_x",
                "spacing.toolbar_padding_y",
            ],
            Self::Tab => &[
                "color.tab_background",
                "color.tab_text",
                "color.tab_background_hover",
                "color.tab_text_active",
                "rounding.tab",
                "spacing.tab_padding_x",
                "size.tab_max_width",
                "size.tab_min_width",
                "font.body",
            ],
            Self::SelectedTab => &[
                "color.tab_background_active",
                "color.tab_text_active",
                "rounding.tab",
                "spacing.tab_padding_x",
                "size.tab_max_width",
                "size.tab_min_width",
                "font.body",
            ],
            Self::NewTabButton | Self::CloseTabButton => &[
                "color.text",
                "color.widget_background_hover",
                "color.widget_border_hover",
                "color.widget_background_active",
                "color.text_strong",
                "rounding.widget",
                "size.nav_button",
                "font.button",
            ],
            Self::NavButton => &[
                "color.widget_background",
                "color.text",
                "color.widget_border",
                "color.widget_background_hover",
                "color.widget_border_hover",
                "color.text_strong",
                "color.widget_background_active",
                "color.accent",
                "rounding.widget",
                "size.nav_button",
                "font.icon",
                "spacing.item_x",
            ],
            Self::Toolbar => &[
                "color.toolbar_background",
                "size.toolbar_height",
                "spacing.toolbar_padding_x",
                "spacing.toolbar_padding_y",
                "spacing.item_x",
                "rounding.toolbar",
            ],
            Self::ToolbarBorder => &["color.toolbar_border", "size.border_width"],
            Self::AddressBar => &[
                "color.input_background",
                "color.text",
                "color.text_weak",
                "color.address_bar_border",
                "color.address_bar_border_focus",
                "color.selection",
                "rounding.address_bar",
                "size.address_bar_height",
                "spacing.address_bar_padding_x",
                "size.border_width",
                "font.body",
            ],
            Self::LoadingIndicator => &["color.loading_indicator", "size.icon"],
            Self::MessageStrip => &["color.panel_background", "color.error", "font.body"],
            Self::BookmarkStar => &["color.bookmark_star", "color.text_weak", "size.icon"],
            Self::LibraryPanel => &[
                "color.panel_background",
                "size.library_panel_width",
                "spacing.menu_padding",
                "color.text_weak",
            ],
            Self::ListRow => &[
                "color.list_row_hover",
                "color.text",
                "color.text_weak",
                "font.body",
                "font.small",
                "spacing.list_row_padding_x",
                "spacing.list_row_padding_y",
                "rounding.list_row",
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
    ) -> bool {
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.heading("Theme editor");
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
                egui::CollapsingHeader::new("All tokens")
                    .id_salt("all-tokens")
                    .show(ui, |ui| {
                        let names = Tokens::names();
                        let names: Vec<&str> = names.iter().map(String::as_str).collect();
                        changed |= self.token_rows(ui, "all", tokens, &names);
                    });
            });
        if changed {
            self.changed_at = Some(Instant::now());
        }
        changed
    }

    /// One row per token: its name and a control to change its value.
    fn token_rows(&mut self, ui: &mut Ui, salt: &str, tokens: &mut Tokens, names: &[&str]) -> bool {
        let mut changed = false;
        egui::Grid::new(salt)
            .num_columns(2)
            .spacing([8.0, 6.0])
            .show(ui, |ui| {
                for &name in names {
                    let Some(value) = tokens.get(name) else {
                        continue;
                    };
                    ui.label(name).on_hover_text(name);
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
            let edit = ui.add(egui::TextEdit::singleline(&mut text).desired_width(80.0));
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

//! The bookmarks and history panel, and the data behind it.
//!
//! The panel opens on the left of the page with the Bookmarks or History button (or
//! Ctrl+Shift+O / Ctrl+H). It lists the saved pages; click one to open it, middle-click (or
//! Ctrl+click) to open it in a new tab, and `×` to delete it. Like the rest of the chrome,
//! drawing only produces [`Action`]s; the app changes the data afterwards.

use std::path::Path;
use std::time::Instant;

use egui::text::{LayoutJob, TextWrapping};
use egui::{Button, Color32, FontId, Pos2, Rect, Sense, Shape, Stroke, Ui, pos2, vec2};
use url::Url;

use crate::address;
use crate::bookmarks::{self, Bookmarks};
use crate::chrome::{Action, ChromeState};
use crate::editor::Element;
use crate::history::{self, History};
use crate::store;
use crate::theme::Tokens;

/// Which list the panel shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Bookmarks,
    History,
}

impl Section {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bookmarks => "Bookmarks",
            Self::History => "History",
        }
    }
}

/// Bookmarks and history, loaded from the data folder.
pub struct Library {
    pub bookmarks: Bookmarks,
    pub history: History,
    /// The latest problem reading or writing the files, shown in the panel.
    pub error: Option<String>,
}

impl Library {
    pub fn load(dir: &Path) -> Self {
        let (bookmarks, bookmarks_error) = Bookmarks::load(&dir.join(bookmarks::FILE_NAME));
        let (history, history_error) = History::load(&dir.join(history::FILE_NAME));
        let errors: Vec<String> = [bookmarks_error, history_error]
            .into_iter()
            .flatten()
            .collect();
        for err in &errors {
            eprintln!("library: {err}");
        }
        Self {
            bookmarks,
            history,
            error: (!errors.is_empty()).then(|| errors.join("; ")),
        }
    }

    /// When the next file write is due, if anything changed.
    pub fn save_due(&self) -> Option<Instant> {
        [self.bookmarks.save_due(), self.history.save_due()]
            .into_iter()
            .flatten()
            .min()
    }

    /// Write the files whose write is due by `now`. Pass `None` to write every change
    /// straight away (when the browser closes).
    pub fn save(&mut self, now: Option<Instant>) {
        let due = |at: Option<Instant>| at.is_some_and(|at| now.is_none_or(|now| now >= at));
        let mut results = Vec::new();
        if due(self.bookmarks.save_due()) {
            results.push(self.bookmarks.save());
        }
        if due(self.history.save_due()) {
            results.push(self.history.save());
        }
        for result in results {
            if let Err(err) = result {
                eprintln!("library: {err}");
                self.error = Some(err);
            }
        }
    }
}

/// The folder the files live in, for messages.
pub fn data_dir_display() -> String {
    std::path::absolute(store::data_dir())
        .unwrap_or_else(|_| store::data_dir())
        .display()
        .to_string()
}

/// Whether the page at `url` can be bookmarked (web pages and local files can).
pub fn can_bookmark(url: Option<&Url>) -> bool {
    url.is_some_and(history::worth_keeping)
}

/// One row of a list.
struct Row<'a> {
    url: &'a str,
    title: &'a str,
    /// Small text before the address, such as "5 min ago".
    note: Option<String>,
}

/// The panel's contents: a header to switch lists, then the list.
pub fn panel(
    ui: &mut Ui,
    t: &Tokens,
    library: &Library,
    section: Section,
    state: &mut ChromeState,
    actions: &mut Vec<Action>,
) {
    ui.horizontal(|ui| {
        for s in [Section::Bookmarks, Section::History] {
            if ui.selectable_label(s == section, s.label()).clicked() && s != section {
                actions.push(Action::ShowLibrary(s));
            }
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let close = ui
                .add(Button::new("×").frame_when_inactive(false))
                .on_hover_text("Close this panel");
            state.mark(close.rect, Element::CloseTabButton);
            if close.clicked() {
                actions.push(Action::CloseLibrary);
            }
        });
    });
    ui.add_space(t.spacing.item_y);

    if let Some(err) = &library.error {
        let color = ui.visuals().error_fg_color;
        ui.colored_label(color, err);
        ui.add_space(t.spacing.item_y);
    }

    let now = store::now();
    let rows: Vec<Row> = match section {
        Section::Bookmarks => library
            .bookmarks
            .list()
            .iter()
            .map(|b| Row {
                url: &b.url,
                title: &b.title,
                note: None,
            })
            .collect(),
        Section::History => {
            history_header(ui, t, library.history.entries().is_empty(), state, actions);
            library
                .history
                .entries()
                .iter()
                .map(|v| Row {
                    url: &v.url,
                    title: &v.title,
                    note: Some(history::ago(v.last_visit, now)),
                })
                .collect()
        }
    };

    if rows.is_empty() {
        let text = match section {
            Section::Bookmarks => {
                "No bookmarks yet. Click the star at the end of the address bar to save the page you are on."
            }
            Section::History => "No history yet. Pages you visit show up here.",
        };
        ui.label(egui::RichText::new(text).color(Color32::from(t.color.text_weak)));
        return;
    }

    let title_font = FontId::proportional(t.font.body);
    let small_font = FontId::proportional(t.font.small);
    let line = |font: &FontId| {
        ui.painter()
            .layout_no_wrap("Ag".to_owned(), font.clone(), Color32::WHITE)
            .size()
            .y
    };
    let row_height = 2.0 * t.spacing.list_row_padding_y
        + line(&title_font)
        + t.spacing.item_y / 2.0
        + line(&small_font);
    let gap = t.spacing.item_y / 2.0;
    egui::ScrollArea::vertical().auto_shrink(false).show_rows(
        ui,
        row_height,
        rows.len(),
        |ui, range| {
            ui.spacing_mut().item_spacing.y = gap;
            for row in &rows[range] {
                list_row(ui, t, row, row_height, section, state, actions);
            }
        },
    );
}

/// "Clear history", and the question that makes sure it was meant.
fn history_header(
    ui: &mut Ui,
    t: &Tokens,
    empty: bool,
    state: &mut ChromeState,
    actions: &mut Vec<Action>,
) {
    if state.confirm_clear_history {
        ui.label("Delete all history? This can't be undone.");
        ui.horizontal(|ui| {
            let clear = ui.button("Delete all");
            state.mark(clear.rect, Element::NavButton);
            if clear.clicked() {
                actions.push(Action::ClearHistory);
                state.confirm_clear_history = false;
            }
            let cancel = ui.button("Cancel");
            state.mark(cancel.rect, Element::NavButton);
            if cancel.clicked() {
                state.confirm_clear_history = false;
            }
        });
    } else {
        let clear = ui.add_enabled(!empty, Button::new("Clear history…"));
        state.mark(clear.rect, Element::NavButton);
        if clear.clicked() {
            state.confirm_clear_history = true;
        }
    }
    ui.add_space(t.spacing.item_y);
}

fn list_row(
    ui: &mut Ui,
    t: &Tokens,
    row: &Row,
    height: f32,
    section: Section,
    state: &mut ChromeState,
    actions: &mut Vec<Action>,
) {
    let (rect, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    state.mark(rect, Element::ListRow);
    let hovered = ui.rect_contains_pointer(rect);
    if hovered {
        ui.painter().rect_filled(
            rect,
            crate::theme::egui_style::radius(t.rounding.list_row),
            Color32::from(t.color.list_row_hover),
        );
    }

    let pad_x = t.spacing.list_row_padding_x;
    let pad_y = t.spacing.list_row_padding_y;
    let close_size = (t.size.nav_button * 0.75).min(rect.height());
    let close_rect = Rect::from_center_size(
        pos2(
            rect.right() - pad_x / 2.0 - close_size / 2.0,
            rect.center().y,
        ),
        vec2(close_size, close_size),
    );
    let text_width = (close_rect.left() - t.spacing.item_x / 2.0 - rect.left() - pad_x).max(0.0);

    let title = if row.title.trim().is_empty() {
        address::display(Url::parse(row.url).ok().as_ref())
    } else {
        row.title.to_owned()
    };
    let strong = if hovered {
        t.color.text_strong
    } else {
        t.color.text
    };
    let title_galley = one_line(ui, title, t.font.body, strong.into(), text_width);
    let title_height = title_galley.size().y;
    let top = pos2(rect.left() + pad_x, rect.top() + pad_y);
    ui.painter()
        .galley(top, title_galley, Color32::from(t.color.text));

    let detail = match &row.note {
        Some(note) => format!("{note} · {}", row.url),
        None => row.url.to_owned(),
    };
    let weak = Color32::from(t.color.text_weak);
    let detail_galley = one_line(ui, detail, t.font.small, weak, text_width);
    let detail_pos = top + vec2(0.0, title_height + t.spacing.item_y / 2.0);
    ui.painter().galley(detail_pos, detail_galley, weak);

    let (what, tip) = match section {
        Section::Bookmarks => (
            Action::RemoveBookmark(row.url.to_owned()),
            "Delete bookmark",
        ),
        Section::History => (
            Action::RemoveHistory(row.url.to_owned()),
            "Remove from history",
        ),
    };
    // Only offer delete on the row under the pointer, so the list stays calm.
    if hovered {
        let close = ui
            .put(close_rect, Button::new("×").frame_when_inactive(false))
            .on_hover_text(tip);
        state.mark(close.rect, Element::CloseTabButton);
        if close.clicked() {
            actions.push(what);
            return;
        }
    }
    let new_tab =
        response.middle_clicked() || (response.clicked() && ui.input(|i| i.modifiers.command));
    if new_tab || response.clicked() {
        actions.push(Action::Open {
            url: row.url.to_owned(),
            new_tab,
        });
    }
    response.on_hover_text(format!(
        "{}\nClick to open, middle-click or Ctrl+click for a new tab",
        row.url
    ));
}

fn one_line(
    ui: &Ui,
    text: String,
    size: f32,
    color: Color32,
    width: f32,
) -> std::sync::Arc<egui::Galley> {
    let mut job = LayoutJob::simple_singleline(text, FontId::proportional(size), color);
    job.wrap = TextWrapping::truncate_at_width(width);
    ui.painter().layout_job(job)
}

/// The star at the end of the address bar: filled when the page is bookmarked. Drawn with
/// shapes, so it does not depend on which symbols the fonts have.
pub fn star_button(
    ui: &mut Ui,
    t: &Tokens,
    saved: bool,
    enabled: bool,
    state: &mut ChromeState,
    actions: &mut Vec<Action>,
) {
    let size = t.size.icon + 6.0;
    // Clickable even when the page can't be saved, so a click always gets an answer.
    let (rect, response) = ui.allocate_exact_size(vec2(size, size), Sense::click());
    state.mark(rect, Element::BookmarkStar);
    if response.hovered() {
        ui.painter().rect_filled(
            rect,
            crate::theme::egui_style::radius(t.rounding.widget),
            Color32::from(t.color.widget_background_hover),
        );
    }
    let color = if saved {
        Color32::from(t.color.bookmark_star)
    } else if enabled && response.hovered() {
        Color32::from(t.color.text_strong)
    } else if enabled {
        Color32::from(t.color.text_weak)
    } else {
        // Faded: this page can't be bookmarked.
        Color32::from(t.color.text_weak).gamma_multiply(0.4)
    };
    let points = star_points(rect.center(), t.size.icon / 2.0);
    if saved {
        fill_star(ui, &points, color);
    } else {
        let stroke = Stroke::new(t.size.border_width.clamp(1.0, 2.0), color);
        ui.painter()
            .add(Shape::closed_line(points.to_vec(), stroke));
    }
    let key = if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    };
    let tip = match (enabled, saved) {
        (false, _) => CANT_BOOKMARK.to_owned(),
        (true, false) => format!("Bookmark this page ({key}+D)"),
        (true, true) => format!("Remove this bookmark ({key}+D)"),
    };
    let response = response.on_hover_text(tip);
    if response.clicked() {
        actions.push(Action::ToggleBookmark);
    }
    star_notice(ui, t, rect, state);
}

const CANT_BOOKMARK: &str =
    "This page can't be bookmarked. Open a web page (like servo.org) or a file first.";

/// How long the "can't be bookmarked" note stays up.
pub const STAR_NOTICE_FOR: std::time::Duration = std::time::Duration::from_secs(4);

/// The note under the star after trying to bookmark a page that can't be saved.
fn star_notice(ui: &Ui, t: &Tokens, star: Rect, state: &mut ChromeState) {
    let Some(until) = state.star_notice_until else {
        return;
    };
    let now = Instant::now();
    if now >= until {
        state.star_notice_until = None;
        return;
    }
    ui.ctx().request_repaint_after(until - now);
    egui::Area::new(egui::Id::unique("star-notice"))
        .order(egui::Order::Tooltip)
        .pivot(egui::Align2::RIGHT_TOP)
        .fixed_pos(star.right_bottom() + vec2(0.0, t.spacing.item_y))
        .show(ui.ctx(), |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.label(CANT_BOOKMARK);
            });
        });
}

/// The ten corners of a five-pointed star, point up, starting at the top: outer and inner
/// corners alternate.
fn star_points(center: Pos2, radius: f32) -> [Pos2; 10] {
    let inner = radius * 0.45;
    std::array::from_fn(|i| {
        let r = if i % 2 == 0 { radius } else { inner };
        let angle = -std::f32::consts::FRAC_PI_2 + i as f32 * std::f32::consts::PI / 5.0;
        center + vec2(angle.cos(), angle.sin()) * r
    })
}

/// A star is not convex, so it is filled as its inner pentagon plus five point triangles.
fn fill_star(ui: &Ui, points: &[Pos2; 10], color: Color32) {
    let inner: Vec<Pos2> = points.iter().skip(1).step_by(2).copied().collect();
    let painter = ui.painter();
    painter.add(Shape::convex_polygon(inner, color, Stroke::NONE));
    for i in (0..10).step_by(2) {
        let tip = points[i];
        let left = points[(i + 9) % 10];
        let right = points[i + 1];
        painter.add(Shape::convex_polygon(
            vec![left, tip, right],
            color,
            Stroke::NONE,
        ));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_pages_and_files_can_be_bookmarked() {
        let url = |s: &str| Url::parse(s).ok();
        assert!(can_bookmark(url("https://servo.org/").as_ref()));
        assert!(can_bookmark(url("file:///C:/page.html").as_ref()));
        assert!(!can_bookmark(url("about:blank").as_ref()));
        assert!(!can_bookmark(url("data:text/html,hi").as_ref()));
        assert!(!can_bookmark(None));
    }

    #[test]
    fn star_points_alternate_outer_and_inner() {
        let p = star_points(pos2(0.0, 0.0), 10.0);
        assert!((p[0].y + 10.0).abs() < 1e-4, "first point is straight up");
        assert!((p[1].to_vec2().length() - 4.5).abs() < 1e-4);
    }
}

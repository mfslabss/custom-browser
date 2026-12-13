//! The new-tab page: drawn by the browser itself (not by Servo) on top of the app
//! background, with your bookmarks and recently visited pages as tiles.
//!
//! It is shown instead of the blank page whenever the selected tab has nothing loaded
//! (`about:blank`). It costs nothing while you look at it: like the rest of the chrome it
//! is only drawn again when something changes.

use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, Ui, pos2, vec2};

use crate::chrome::Action;
use crate::library::Library;
use crate::theme::{Tokens, egui_style};

/// How many bookmark tiles show at most (two rows), and how many recent pages (one row).
const BOOKMARK_TILES: usize = 8;
const RECENT_TILES: usize = 4;

/// Whether the new-tab page should show for this address.
pub fn shows_for(url: Option<&url::Url>) -> bool {
    url.is_none_or(|u| u.as_str() == "about:blank")
}

/// Draw the page into `rect` (the area where web pages go).
/// `on_picture` is true when a background picture shows behind the page; the content then
/// sits on a see-through card so it stays readable.
pub fn show(
    ui: &mut Ui,
    t: &Tokens,
    library: &Library,
    on_picture: bool,
    actions: &mut Vec<Action>,
) {
    let area = ui.max_rect();
    let width = (area.width() - 64.0).clamp(240.0, 760.0);
    let column = Rect::from_min_size(
        pos2(
            area.center().x - width / 2.0,
            area.top() + area.height() * 0.16,
        ),
        vec2(width, area.height() * 0.8),
    );
    let column = column.intersect(area);
    let mut ui = ui.new_child(egui::UiBuilder::new().max_rect(column));
    if !on_picture {
        // Plain colours behind: no card needed.
        ui.add_space(28.0);
        contents(&mut ui, t, library, actions);
        return;
    }
    // Over a picture, everything sits on one see-through card, so the text stays readable.
    egui::Frame::new()
        .fill(Color32::from(t.color.panel_background).gamma_multiply(0.78))
        .stroke(Stroke::new(
            t.size.border_width,
            Color32::from(t.color.toolbar_border).gamma_multiply(0.6),
        ))
        .corner_radius(egui_style::radius(t.rounding.window * 1.5))
        .shadow(egui_style::shadow(t, 6.0, 2.0))
        .inner_margin(egui::Margin::same(28))
        .show(&mut ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui, t, library, actions);
        });
}

fn contents(ui: &mut Ui, t: &Tokens, library: &Library, actions: &mut Vec<Action>) {
    ui.vertical_centered(|ui| {
        ui.label(
            RichText::new("New tab")
                .size(t.font.heading * 1.6)
                .color(t.color.text_strong)
                .strong(),
        );
        ui.add_space(t.spacing.item_y);
        ui.label(
            RichText::new("Type in the address bar above to search or go to a site.")
                .color(t.color.text_weak),
        );
    });
    ui.add_space(t.spacing.window_padding * 2.5);

    let bookmarks: Vec<(&str, &str)> = library
        .bookmarks
        .list()
        .iter()
        .rev()
        .take(BOOKMARK_TILES)
        .map(|b| (b.title.as_str(), b.url.as_str()))
        .collect();
    let mut recent: Vec<&crate::history::Visit> = library.history.entries().iter().collect();
    recent.sort_by_key(|v| std::cmp::Reverse(v.last_visit));
    let recent: Vec<(&str, &str)> = recent
        .into_iter()
        .filter(|v| !library.bookmarks.contains(&v.url))
        .take(RECENT_TILES)
        .map(|v| (v.title.as_str(), v.url.as_str()))
        .collect();

    if bookmarks.is_empty() && recent.is_empty() {
        ui.vertical_centered(|ui| {
            ui.label(
                RichText::new(
                    "Your bookmarks and recent pages will show here. \
                     Click the star in the address bar to bookmark a page.",
                )
                .color(t.color.text_weak),
            );
        });
        return;
    }
    for (heading, tiles) in [("Bookmarks", bookmarks), ("Recent", recent)] {
        if tiles.is_empty() {
            continue;
        }
        ui.label(
            RichText::new(heading)
                .size(t.font.small)
                .color(t.color.text_weak)
                .strong(),
        );
        ui.add_space(t.spacing.item_y);
        tile_grid(ui, t, &tiles, actions);
        ui.add_space(t.spacing.window_padding * 1.5);
    }
}

/// A wrapping row of tiles: a round badge with the site's first letter, and its title.
fn tile_grid(ui: &mut Ui, t: &Tokens, tiles: &[(&str, &str)], actions: &mut Vec<Action>) {
    let gap = t.spacing.item_x * 2.0;
    let per_row = 4.0;
    let tile_w = ((ui.available_width() - gap * (per_row - 1.0)) / per_row).max(80.0);
    let tile = vec2(tile_w, 80.0);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(gap, gap);
        for &(title, url) in tiles {
            let (rect, response) = ui.allocate_exact_size(tile, Sense::click());
            let hover = ui
                .ctx()
                .animate_bool(response.id.with("hover"), response.hovered());
            let painter = ui.painter();
            let radius = egui_style::radius(t.rounding.window);
            // A soft shadow that grows a little under the pointer.
            let shadow = egui_style::shadow(t, 1.0 + 2.0 * hover, 0.3 + 0.4 * hover);
            painter.add(shadow.as_shape(rect, radius));
            let fill = egui_style::lerp_color(
                t.color.toolbar_background.into(),
                t.color.widget_background_hover.into(),
                hover,
            );
            painter.rect(
                rect,
                radius,
                fill,
                Stroke::new(t.size.border_width, Color32::from(t.color.toolbar_border)),
                egui::StrokeKind::Inside,
            );
            let host = host(url);
            let letter = host
                .chars()
                .next()
                .map(|c| c.to_uppercase().collect::<String>())
                .unwrap_or_else(|| "?".to_owned());
            let badge = pos2(rect.center().x, rect.top() + 28.0);
            painter.circle_filled(
                badge,
                16.0,
                Color32::from(t.color.accent).gamma_multiply(0.22),
            );
            painter.text(
                badge,
                Align2::CENTER_CENTER,
                letter,
                FontId::proportional(t.font.body + 2.0),
                t.color.accent.into(),
            );
            let name = if title.trim().is_empty() {
                &host
            } else {
                title
            };
            let mut job = egui::text::LayoutJob::simple_singleline(
                name.to_owned(),
                FontId::proportional(t.font.small),
                t.color.text.into(),
            );
            job.wrap = egui::text::TextWrapping::truncate_at_width(rect.width() - 16.0);
            let galley = painter.layout_job(job);
            painter.galley(
                pos2(
                    rect.center().x - galley.size().x / 2.0,
                    rect.bottom() - 28.0,
                ),
                galley,
                t.color.text.into(),
            );
            let response = response.on_hover_text(url);
            if response.clicked() || response.middle_clicked() {
                actions.push(Action::Open {
                    url: url.to_owned(),
                    new_tab: response.middle_clicked() || ui.input(|i| i.modifiers.command),
                });
            }
        }
    });
}

/// The site's name for a tile: the host without `www.`, else the address.
fn host(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_owned())
        })
        .unwrap_or_else(|| url.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_tabs_get_the_page() {
        assert!(shows_for(None));
        assert!(shows_for(Some(&url::Url::parse("about:blank").unwrap())));
        assert!(!shows_for(Some(
            &url::Url::parse("https://servo.org/").unwrap()
        )));
        assert_eq!(host("https://www.servo.org/x"), "servo.org");
    }
}

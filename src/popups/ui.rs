//! Drawing the dropdown lists and page dialogs over the page, and the switches for them in
//! the Limits panel. Colours, corners and spacing come from the theme tokens through the
//! egui style (window and menu frames), so the boxes follow the theme.

use egui::{Align, Color32, Id, Key, Layout, Order, RichText, Ui, pos2, vec2};
use servo::{ContextMenuItem, SelectElementOptionOrOptgroup, SimpleDialog};

use super::{EXPERIMENTAL, Item, Kind, Popups};
use crate::browser::Browser;

/// Widest a dialog gets, in points.
const DIALOG_WIDTH: f32 = 420.0;
/// Tallest a dropdown list gets before it scrolls, in points.
const LIST_HEIGHT: f32 = 320.0;

/// How a box was answered this frame.
enum Answer {
    Ok,
    Cancel,
}

/// Draw what the selected tab's page is waiting on, over `page_rect` (in points).
pub fn show(ui: &mut Ui, popups: &mut Popups, browser: &Browser, page_rect: egui::Rect) {
    let awake: Vec<_> = browser
        .tabs()
        .iter()
        .filter_map(|t| t.webview().map(|w| w.id()))
        .collect();
    popups.retain_tabs(&awake);
    let webview = browser.active();
    let tab = webview.id();

    if let Some(site) = popups.blocked_site(tab, webview.url().as_ref()) {
        blocked_note(ui, popups, tab, &site, page_rect);
    }
    let Some(index) = popups.current(tab) else {
        return;
    };
    let ctx = ui.ctx().clone();
    let item = &mut popups.items[index];
    let first_frame = !std::mem::replace(&mut item.shown, true);
    match &mut item.kind {
        Kind::Dropdown { .. } => {
            if let Some(done) = dropdown(&ctx, item, page_rect) {
                let item = popups.items.remove(index);
                if let (
                    true,
                    Kind::Dropdown {
                        mut control,
                        picked,
                    },
                ) = (done, item.kind)
                {
                    control.select(picked);
                    control.submit();
                }
                // Not done: dropping the item gives the page back its old selection.
                ctx.request_repaint();
            }
        }
        Kind::Menu { .. } => {
            if let Some(done) = page_menu(&ctx, item, page_rect) {
                let item = popups.items.remove(index);
                if let Kind::Menu { menu, .. } = item.kind {
                    match done {
                        Some(action) => menu.select(action),
                        None => menu.dismiss(),
                    }
                }
                ctx.request_repaint();
            }
        }
        Kind::Dialog { .. } | Kind::Leave(_) => {
            // Dim the page so the box clearly belongs to it.
            ctx.layer_painter(egui::LayerId::new(
                Order::Middle,
                Id::unique("page-dialog-dim"),
            ))
            .rect_filled(page_rect, 0.0, Color32::from_black_alpha(110));
            if let Some(answer) = dialog(&ctx, item, page_rect, first_frame) {
                let item = popups.items.remove(index);
                let block = item.block_ticked;
                answer_dialog(item, answer);
                if block {
                    popups.block(tab);
                }
                ctx.request_repaint();
            }
        }
    }
}

fn answer_dialog(item: Item, answer: Answer) {
    match (item.kind, answer) {
        (Kind::Dialog { dialog, text }, Answer::Ok) => match dialog {
            SimpleDialog::Prompt(mut prompt) => {
                prompt.set_current_value(&text);
                prompt.confirm();
            }
            SimpleDialog::Alert(alert) => alert.confirm(),
            SimpleDialog::Confirm(confirm) => confirm.confirm(),
        },
        (Kind::Dialog { dialog, .. }, Answer::Cancel) => match dialog {
            SimpleDialog::Prompt(prompt) => prompt.dismiss(),
            SimpleDialog::Alert(alert) => alert.confirm(),
            SimpleDialog::Confirm(confirm) => confirm.dismiss(),
        },
        (Kind::Leave(request), Answer::Ok) => request.allow(),
        (Kind::Leave(request), Answer::Cancel) => request.deny(),
        (Kind::Dropdown { .. } | Kind::Menu { .. }, _) => {}
    }
}

/// The list of a dropdown, under (or above) the `<select>` it belongs to. Returns
/// `Some(true)` when an option was picked, `Some(false)` when it was closed without one.
fn dropdown(ctx: &egui::Context, item: &mut Item, page_rect: egui::Rect) -> Option<bool> {
    let Kind::Dropdown { control, picked } = &mut item.kind else {
        return None;
    };
    // Servo gives the select's place in the page in device pixels.
    let ppp = ctx.pixels_per_point();
    let at = control.position();
    let field = egui::Rect::from_min_max(
        page_rect.min + vec2(at.min.x as f32, at.min.y as f32) / ppp,
        page_rect.min + vec2(at.max.x as f32, at.max.y as f32) / ppp,
    );
    let below = page_rect.bottom() - field.bottom();
    let above = field.top() - page_rect.top();
    let open_up = below < LIST_HEIGHT.min(160.0) && above > below;
    let room = if open_up { above } else { below } - 8.0;
    let width = field.width().max(120.0);
    let multiple = control.allow_select_multiple();

    let mut result = None;
    let area = egui::Area::new(Id::unique("page-dropdown"))
        .order(Order::Foreground)
        .fixed_pos(if open_up {
            field.left_top()
        } else {
            field.left_bottom() + vec2(0.0, 2.0)
        })
        .pivot(if open_up {
            egui::Align2::LEFT_BOTTOM
        } else {
            egui::Align2::LEFT_TOP
        })
        .constrain_to(page_rect)
        .show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                // As wide as the select, or the longest option if that is wider.
                let font = egui::TextStyle::Button.resolve(ui.style());
                let longest = labels(control.options())
                    .map(|label| {
                        ui.painter()
                            .layout_no_wrap(label.to_owned(), font.clone(), Color32::WHITE)
                            .size()
                            .x
                    })
                    .fold(0.0, f32::max);
                let padding = ui.spacing().button_padding.x * 2.0 + ui.spacing().indent;
                let width = width.max(longest + padding).min(page_rect.width() - 24.0);
                ui.set_width(width);
                egui::ScrollArea::vertical()
                    .max_height(room.clamp(80.0, LIST_HEIGHT))
                    .show(ui, |ui| {
                        for entry in control.options() {
                            match entry {
                                SelectElementOptionOrOptgroup::Option(option) => {
                                    if option_row(ui, option, picked, multiple) && !multiple {
                                        result = Some(true);
                                    }
                                }
                                SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                                    ui.label(RichText::new(label).weak().strong());
                                    ui.indent(label, |ui| {
                                        for option in options {
                                            if option_row(ui, option, picked, multiple) && !multiple
                                            {
                                                result = Some(true);
                                            }
                                        }
                                    });
                                }
                            }
                        }
                    });
                if multiple {
                    ui.separator();
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        if ui.button("Done").clicked() {
                            result = Some(true);
                        }
                    });
                }
            });
        });
    if result.is_none()
        && (area.response.clicked_elsewhere() || ctx.input(|i| i.key_pressed(Key::Escape)))
    {
        result = Some(multiple);
    }
    result
}

/// The right-click menu, where the mouse was when it opened. Returns `Some(Some(action))`
/// when an entry was picked, `Some(None)` when it was closed without one. Servo decides
/// which entries exist and which are greyed out (back and forward, copy and paste, link
/// and picture entries); this only draws them.
fn page_menu(
    ctx: &egui::Context,
    item: &mut Item,
    page_rect: egui::Rect,
) -> Option<Option<servo::ContextMenuAction>> {
    let Kind::Menu { menu, at } = &mut item.kind else {
        return None;
    };
    let origin = *at.get_or_insert_with(|| {
        ctx.input(|i| i.pointer.latest_pos())
            .filter(|p| page_rect.contains(*p))
            .unwrap_or_else(|| page_rect.center())
    });
    let mut result = None;
    let area = egui::Area::new(Id::unique("page-menu"))
        .order(Order::Foreground)
        .fixed_pos(origin)
        .constrain_to(page_rect)
        .show(ctx, |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.set_width(190.0);
                ui.spacing_mut().item_spacing.y = 2.0;
                for entry in menu.items() {
                    match entry {
                        ContextMenuItem::Separator => {
                            ui.separator();
                        }
                        ContextMenuItem::Item {
                            label,
                            action,
                            enabled,
                        } => {
                            let button = egui::Button::new(menu_label(*action, label))
                                .frame(false)
                                .min_size(vec2(ui.available_width(), 24.0));
                            if ui.add_enabled(*enabled, button).clicked() {
                                result = Some(Some(*action));
                            }
                        }
                    }
                }
            });
        });
    if result.is_none()
        && (area.response.clicked_elsewhere()
            || ctx.input(|i| i.key_pressed(Key::Escape))
            || ctx.input(|i| i.pointer.secondary_clicked()))
    {
        result = Some(None);
    }
    result
}

/// The words on a menu entry: Servo's own, except where this browser calls things
/// differently ("tab", not "view").
fn menu_label(action: servo::ContextMenuAction, servo_label: &str) -> String {
    use servo::ContextMenuAction as A;
    match action {
        A::OpenLinkInNewWebView => "Open Link in New Tab".to_owned(),
        A::OpenImageInNewView => "Open Image in New Tab".to_owned(),
        _ => servo_label.to_owned(),
    }
}

/// Every label in a dropdown: options and group names.
fn labels(entries: &[SelectElementOptionOrOptgroup]) -> impl Iterator<Item = &str> {
    entries
        .iter()
        .flat_map(|entry| -> Box<dyn Iterator<Item = &str>> {
            match entry {
                SelectElementOptionOrOptgroup::Option(option) => {
                    Box::new(std::iter::once(option.label.as_str()))
                }
                SelectElementOptionOrOptgroup::Optgroup { label, options } => Box::new(
                    std::iter::once(label.as_str()).chain(options.iter().map(|o| o.label.as_str())),
                ),
            }
        })
}

/// One option in a dropdown list. Returns true when it was clicked.
fn option_row(
    ui: &mut Ui,
    option: &servo::SelectElementOption,
    picked: &mut Vec<usize>,
    multiple: bool,
) -> bool {
    let selected = picked.contains(&option.id);
    let label = if option.label.trim().is_empty() {
        " ".to_owned()
    } else {
        option.label.clone()
    };
    let button =
        egui::Button::selectable(selected, label).min_size(vec2(ui.available_width(), 0.0));
    let clicked = ui.add_enabled(!option.is_disabled, button).clicked();
    if clicked {
        if !multiple {
            *picked = vec![option.id];
        } else if selected {
            picked.retain(|id| *id != option.id);
        } else {
            picked.push(option.id);
        }
    }
    clicked
}

/// An `alert`, `confirm` or `prompt` box, or "leave this page?", near the top of the page.
fn dialog(
    ctx: &egui::Context,
    item: &mut Item,
    page_rect: egui::Rect,
    first_frame: bool,
) -> Option<Answer> {
    let width = DIALOG_WIDTH.min(page_rect.width() - 32.0).max(200.0);
    let pos = pos2(page_rect.center().x - width / 2.0, page_rect.top() + 24.0);
    let mut answer = None;
    egui::Area::new(Id::unique("page-dialog"))
        .order(Order::Foreground)
        .fixed_pos(pos)
        .show(ctx, |ui| {
            egui::Frame::window(ui.style())
                .inner_margin(14)
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.spacing_mut().item_spacing.y = ui.spacing().item_spacing.y.max(8.0);
                    let (cancel_label, ok_label, has_cancel) = match &mut item.kind {
                        Kind::Leave(_) => {
                            ui.label(RichText::new("Leave this page?").strong());
                            ui.label(format!(
                                "{} asks you to confirm. Changes you made may not be saved.",
                                item.site
                            ));
                            ("Stay", "Leave", true)
                        }
                        Kind::Dialog { dialog, text } => {
                            ui.label(RichText::new(format!("{} says", item.site)).weak());
                            egui::ScrollArea::vertical()
                                .max_height(240.0)
                                .show(ui, |ui| ui.label(dialog.message()));
                            match dialog {
                                SimpleDialog::Alert(_) => ("", "OK", false),
                                SimpleDialog::Confirm(_) => ("Cancel", "OK", true),
                                SimpleDialog::Prompt(_) => {
                                    let field = ui.add(
                                        egui::TextEdit::singleline(text)
                                            .desired_width(f32::INFINITY),
                                    );
                                    if first_frame {
                                        field.request_focus();
                                    }
                                    if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
                                    {
                                        answer = Some(Answer::Ok);
                                    }
                                    ("Cancel", "OK", true)
                                }
                            }
                        }
                        Kind::Dropdown { .. } | Kind::Menu { .. } => return,
                    };
                    if item.offer_block {
                        ui.checkbox(
                            &mut item.block_ticked,
                            "Don't let this page show more pop-ups",
                        );
                    }
                    ui.add_space(4.0);
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let button = |label| egui::Button::new(label).min_size(vec2(72.0, 26.0));
                        if ui.add(button(ok_label)).clicked() {
                            answer = Some(Answer::Ok);
                        }
                        if has_cancel && ui.add(button(cancel_label)).clicked() {
                            answer = Some(Answer::Cancel);
                        }
                    });
                });
        });
    let text_focused = ctx.memory(|m| m.focused().is_some());
    ctx.input(|i| {
        if i.key_pressed(Key::Escape) {
            answer = Some(Answer::Cancel);
        } else if i.key_pressed(Key::Enter) && !text_focused && answer.is_none() {
            answer = Some(Answer::Ok);
        }
    });
    answer
}

/// A small note at the top of the page while its site's pop-ups are blocked.
fn blocked_note(
    ui: &mut Ui,
    popups: &mut Popups,
    tab: servo::WebViewId,
    site: &str,
    page_rect: egui::Rect,
) {
    egui::Area::new(Id::unique("page-dialogs-blocked"))
        .order(Order::Foreground)
        .fixed_pos(page_rect.right_top() + vec2(-8.0, 8.0))
        .pivot(egui::Align2::RIGHT_TOP)
        .show(ui.ctx(), |ui| {
            egui::Frame::menu(ui.style()).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(if site == super::THIS_PAGE {
                        "Pop-ups from this page are blocked".to_owned()
                    } else {
                        format!("Pop-ups from {site} are blocked")
                    });
                    if ui.small_button("Allow again").clicked() {
                        popups.unblock(tab);
                    }
                });
            });
        });
}

/// The switches, as a section at the end of the Limits panel. Returns true if one changed
/// (the caller applies and saves them).
pub fn settings_section(ui: &mut Ui, popups: &mut Popups) -> bool {
    let before = popups.settings.clone();
    ui.separator();
    ui.heading("Pages");
    let s = &mut popups.settings;
    ui.checkbox(&mut s.dropdowns, "Open dropdown lists");
    ui.label(RichText::new("Off: clicking a dropdown in a page does nothing.").weak());
    ui.checkbox(&mut s.dialogs, "Show page pop-ups");
    ui.label(
        RichText::new(
            "Messages, OK/Cancel questions, text questions and \"leave this page?\" boxes \
             from pages. Off: they are never shown and answered Cancel.",
        )
        .weak(),
    );
    ui.checkbox(&mut s.experimental, "Experimental web features");
    ui.label(
        RichText::new(
            "Turns on parts of the web Servo is still finishing. Some sites work better; \
             a few pages may look wrong or crash their tab. Reload pages after changing; \
             restart if a page still acts the same.",
        )
        .weak(),
    );
    ui.collapsing("What it turns on", |ui| {
        for (name, what) in EXPERIMENTAL {
            ui.label(format!("{name}: {what}"));
        }
    });
    ui.label(RichText::new(format!("Saved in {}", popups.path.display())).weak());
    if let Some(Err(err)) = &popups.last_save {
        ui.colored_label(ui.visuals().error_fg_color, err);
    }
    popups.settings != before
}

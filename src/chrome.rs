//! The browser's own controls, drawn with egui: the tab strip and the toolbar with back,
//! forward, reload and the address bar. Every colour and size comes from the theme tokens.
//!
//! Drawing never changes the browser directly. Clicks and key presses become [`Action`]s
//! that the app carries out after the frame.

use std::collections::HashMap;

use egui::text::{LayoutJob, TextWrapping};
use egui::text_selection::CCursorRange;
use egui::{Button, FontId, Rect, Sense, Spinner, Stroke, TextEdit, Ui, pos2, vec2};
use servo::{LoadStatus, WebView, WebViewId};

use crate::address;
use crate::browser::{Browser, Tab};
use crate::editor::Element;
use crate::library::{self, Library, Section};
use crate::theme::{self, Tokens};

/// Something the person asked the browser to do.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Back,
    Forward,
    Reload,
    /// Make the page in the selected tab bigger or smaller (Ctrl with +, - or 0).
    Zoom(crate::zoom::ZoomStep),
    /// Load what was typed in the address bar.
    Navigate(String),
    NewTab,
    SelectTab(usize),
    CloseTab(usize),
    CloseActiveTab,
    NextTab,
    PreviousTab,
    FocusAddressBar,
    /// The page was clicked: keyboard input goes to it from now on.
    FocusPage,
    /// Turn the theme editor's edit mode on or off.
    ToggleEditor,
    /// Show or hide the Limits panel.
    ToggleLimits,
    /// Open or close the Plugins panel.
    TogglePlugins,
    /// Open or close the Passwords panel.
    TogglePasswords,
    /// Open or close the Notes (export) panel.
    ToggleNotes,
    /// Read the page again for the Notes panel (for example after selecting text).
    CaptureNote,
    /// Open or close the Downloads panel.
    ToggleDownloads,
    /// Open or close the Usage window.
    ToggleUsage,
    /// Bookmark the page in the selected tab, or remove its bookmark.
    ToggleBookmark,
    /// Show the bookmarks or history panel (or hide it, if it already shows that list).
    ShowLibrary(Section),
    CloseLibrary,
    /// Open a saved page, in the selected tab or a new one.
    Open {
        url: String,
        new_tab: bool,
    },
    RemoveBookmark(String),
    RemoveHistory(String),
    ClearHistory,
}

/// What the chrome remembers between frames.
#[derive(Default)]
pub struct ChromeState {
    /// Text typed into the address bar but not loaded yet, per tab.
    pub drafts: HashMap<WebViewId, String>,
    /// Put the cursor in the address bar (and select its text) on the next frame.
    pub focus_address: bool,
    /// Enter was pressed in the address bar (seen in the raw key events, see `main.rs`).
    pub submit_address: bool,
    /// The theme editor is in edit mode (the toolbar's Theme button shows as pressed).
    pub editing: bool,
    /// The Plugins panel is open (its toolbar button shows as pressed).
    pub plugins_open: bool,
    /// The Passwords panel is open (its toolbar button shows as pressed).
    pub passwords_open: bool,
    /// The Export button: hidden (`None`) unless a notes pack is on, else whether its
    /// panel is open.
    pub notes_open: Option<bool>,
    /// The Downloads panel is open, and how many downloads are running and how far along.
    pub downloads_open: bool,
    pub downloads_progress: Option<(usize, Option<u8>)>,
    /// Every part of the chrome drawn this frame and where, back to front, so the theme
    /// editor can tell what was clicked.
    pub regions: Vec<(Rect, Element)>,
    /// The Limits panel is open (its toolbar button shows as pressed).
    pub limits_open: bool,
    /// The Usage window is open (its toolbar button shows as pressed).
    pub usage_open: bool,
    /// Where the Theme button is this frame.
    pub editor_toggle: Option<Rect>,
    /// The bookmarks or history panel is open, showing this list.
    pub library: Option<Section>,
    /// "Clear history" was clicked and is waiting for a yes or no.
    pub confirm_clear_history: bool,
    /// Until when to show "this page can't be bookmarked" under the star, after a click
    /// (or Ctrl+D) on a page that can't be saved.
    pub star_notice_until: Option<std::time::Instant>,
}

impl ChromeState {
    /// Record that `element` was drawn at `rect`, on top of what was recorded before.
    pub fn mark(&mut self, rect: Rect, element: Element) {
        self.regions.push((rect, element));
    }

    /// Record a background, such as a whole panel, behind everything recorded so far.
    pub fn mark_behind(&mut self, rect: Rect, element: Element) {
        self.regions.insert(0, (rect, element));
    }
}

pub fn address_bar_id() -> egui::Id {
    egui::Id::unique("address-bar")
}

/// Text on a tab: the page title, else its address, else "New tab".
pub fn tab_title(webview: &WebView) -> String {
    let title = webview.page_title().unwrap_or_default();
    if !title.trim().is_empty() {
        return title;
    }
    let url = address::display(webview.url().as_ref());
    if url.is_empty() {
        "New tab".to_owned()
    } else {
        url
    }
}

/// A button symbol. The arrows are only in egui's built-in monospace font (Hack).
fn icon(symbol: &str, t: &Tokens) -> egui::RichText {
    egui::RichText::new(symbol).font(FontId::monospace(t.font.icon))
}

fn is_loading(webview: &WebView) -> bool {
    webview.load_status() != LoadStatus::Complete
}

/// Platform name of the main shortcut key, for tooltips.
fn cmd() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd"
    } else {
        "Ctrl"
    }
}

/// The row of tabs, with a button at the end to open a new one.
pub fn tab_strip(
    ui: &mut Ui,
    t: &Tokens,
    browser: &Browser,
    state: &mut ChromeState,
    actions: &mut Vec<Action>,
) {
    let gap = t.spacing.tab_gap;
    let button = t.size.nav_button;
    let count = browser.tabs().len().max(1) as f32;
    // Share the room between the tabs, within the min/max tab widths.
    let room = ui.available_width() - button - gap;
    let width = ((room + gap) / count - gap).clamp(t.size.tab_min_width, t.size.tab_max_width);
    let height = ui.available_height();

    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        for (index, entry) in browser.tabs().iter().enumerate() {
            let selected = index == browser.active_index();
            tab(
                ui,
                t,
                entry,
                selected,
                vec2(width, height),
                index,
                state,
                actions,
            );
        }
        let new_tab = ui
            .add(
                Button::new("+")
                    .min_size(vec2(button, button))
                    .frame_when_inactive(false),
            )
            .on_hover_text(format!("New tab ({}+T)", cmd()));
        state.mark(new_tab.rect, Element::NewTabButton);
        if new_tab.clicked() {
            actions.push(Action::NewTab);
        }
    });
}

fn tab(
    ui: &mut Ui,
    t: &Tokens,
    entry: &Tab,
    selected: bool,
    size: egui::Vec2,
    index: usize,
    state: &mut ChromeState,
    actions: &mut Vec<Action>,
) {
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let element = if selected {
        Element::SelectedTab
    } else {
        Element::Tab
    };
    state.mark(rect, element);
    let hovered = ui.rect_contains_pointer(rect);
    let (background, text_color) = theme::egui_style::tab_colors(t, selected, hovered);
    // A sleeping tab's title is faded.
    let text_color = if entry.is_asleep() {
        text_color.gamma_multiply(0.55)
    } else {
        text_color
    };
    ui.painter()
        .rect_filled(rect, theme::egui_style::tab_corners(t), background);

    let pad = t.spacing.tab_padding_x;
    let close_size = (t.size.nav_button * 0.75).min(rect.height());
    let close_rect = Rect::from_center_size(
        pos2(rect.right() - pad - close_size / 2.0, rect.center().y),
        vec2(close_size, close_size),
    );

    // A spinner in front of the title while the page loads.
    let mut text_left = rect.left() + pad;
    if entry.webview().is_some_and(is_loading) {
        let icon = t.size.icon;
        let spinner_rect = Rect::from_center_size(
            pos2(text_left + icon / 2.0, rect.center().y),
            vec2(icon, icon),
        );
        Spinner::new()
            .size(icon)
            .color(t.color.loading_indicator)
            .paint_at(ui, spinner_rect);
        state.mark(spinner_rect, Element::LoadingIndicator);
        text_left += icon + t.spacing.item_x / 2.0;
    }

    let title = entry.title();
    let text_width = (close_rect.left() - t.spacing.item_x / 2.0 - text_left).max(0.0);
    let mut job =
        LayoutJob::simple_singleline(title.clone(), FontId::proportional(t.font.body), text_color);
    job.wrap = TextWrapping::truncate_at_width(text_width);
    let galley = ui.painter().layout_job(job);
    let text_pos = pos2(text_left, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(text_pos, galley, text_color);

    let close = ui
        .put(close_rect, Button::new("×").frame_when_inactive(false))
        .on_hover_text(format!("Close tab ({}+W)", cmd()));
    state.mark(close.rect, Element::CloseTabButton);
    if close.clicked() || response.middle_clicked() {
        actions.push(Action::CloseTab(index));
    } else if response.clicked() {
        actions.push(Action::SelectTab(index));
    }
    if entry.is_asleep() {
        response.on_hover_text(format!(
            "{title}\n(Asleep to save memory. Click to load it again.)"
        ));
    } else {
        response.on_hover_text(title);
    }
}

/// Back, forward, reload, the bookmarks, history and theme buttons, and the address bar.
pub fn toolbar(
    ui: &mut Ui,
    t: &Tokens,
    browser: &Browser,
    library: &Library,
    state: &mut ChromeState,
    actions: &mut Vec<Action>,
) {
    let webview = browser.active();
    let button = vec2(t.size.nav_button, t.size.nav_button);
    let back_key = if cfg!(target_os = "macos") {
        "Cmd+["
    } else {
        "Alt+Left"
    };
    let forward_key = if cfg!(target_os = "macos") {
        "Cmd+]"
    } else {
        "Alt+Right"
    };

    ui.horizontal_centered(|ui| {
        let back = ui
            .add_enabled(
                webview.can_go_back(),
                Button::new(icon("←", t)).min_size(button),
            )
            .on_hover_text(format!("Back ({back_key})"));
        state.mark(back.rect, Element::NavButton);
        if back.clicked() {
            actions.push(Action::Back);
        }
        let forward = ui
            .add_enabled(
                webview.can_go_forward(),
                Button::new(icon("→", t)).min_size(button),
            )
            .on_hover_text(format!("Forward ({forward_key})"));
        state.mark(forward.rect, Element::NavButton);
        if forward.clicked() {
            actions.push(Action::Forward);
        }
        let reload = ui
            .add(Button::new(icon("↻", t)).min_size(button))
            .on_hover_text(format!("Reload ({}+R or F5)", cmd()));
        state.mark(reload.rect, Element::NavButton);
        if reload.clicked() {
            actions.push(Action::Reload);
        }
        let (bookmarks_key, history_key) = if cfg!(target_os = "macos") {
            ("Cmd+Shift+O", "Cmd+Y")
        } else {
            ("Ctrl+Shift+O", "Ctrl+H")
        };
        for (section, key) in [
            (Section::Bookmarks, bookmarks_key),
            (Section::History, history_key),
        ] {
            let button = ui
                .add(
                    Button::new(section.label())
                        .selected(state.library == Some(section))
                        .min_size(button),
                )
                .on_hover_text(format!(
                    "Show your {} ({key})",
                    section.label().to_lowercase()
                ));
            state.mark(button.rect, Element::NavButton);
            if button.clicked() {
                actions.push(Action::ShowLibrary(section));
            }
        }
        let theme_button = ui
            .add(
                Button::new("Theme")
                    .selected(state.editing)
                    .min_size(button),
            )
            .on_hover_text(format!(
                "Edit the browser's colours and sizes ({}+Shift+E)",
                cmd()
            ));
        state.editor_toggle = Some(theme_button.rect);
        if theme_button.clicked() {
            actions.push(Action::ToggleEditor);
        }
        let limits_button = ui
            .add(
                Button::new("Limits")
                    .selected(state.limits_open)
                    .min_size(button),
            )
            .on_hover_text(format!(
                "Limit how much CPU and memory the browser uses ({}+Shift+L)",
                cmd()
            ));
        if limits_button.clicked() {
            actions.push(Action::ToggleLimits);
        }
        actions.extend(crate::usage_window::toolbar_button(ui, t, state.usage_open));
        actions.extend(crate::plugin_panel::toolbar_button(
            ui,
            t,
            state.plugins_open,
        ));
        actions.extend(crate::passwords::panel::toolbar_button(
            ui,
            t,
            state.passwords_open,
        ));
        actions.extend(crate::notes::toolbar_button(ui, t, state.notes_open));
        actions.extend(crate::downloads::panel::toolbar_button(
            ui,
            t,
            state.downloads_open,
            state.downloads_progress,
        ));
        address_bar(ui, t, webview, library, state, actions);
    });
}

fn address_bar(
    ui: &mut Ui,
    t: &Tokens,
    webview: &WebView,
    library: &Library,
    state: &mut ChromeState,
    actions: &mut Vec<Action>,
) {
    let id = address_bar_id();
    let focus_requested = std::mem::take(&mut state.focus_address);
    if focus_requested {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let focused = ui.memory(|m| m.has_focus(id));
    let tab = webview.id();
    let mut text = state
        .drafts
        .get(&tab)
        .cloned()
        .unwrap_or_else(|| address::display(webview.url().as_ref()));

    let height = t.size.address_bar_height - 2.0 * t.size.border_width;
    let icon = t.size.icon;
    // Parts drawn inside the address bar (the star) are recorded in front of it.
    let first_inside = state.regions.len();
    let frame = theme::egui_style::address_bar_frame(t, focused).show(ui, |ui| {
        ui.horizontal_centered(|ui| {
            // Leave room for the loading spinner and the bookmark star.
            let star = t.size.icon + 6.0;
            let width = (ui.available_width() - icon - star - 2.0 * t.spacing.item_x).max(0.0);
            let output = TextEdit::singleline(&mut text)
                .id(id)
                .frame(egui::Frame::NONE)
                .hint_text("Search or type an address")
                .desired_width(width)
                .min_size(vec2(width, height))
                .align(egui::Align2::LEFT_CENTER)
                .show(ui);
            let response = &output.response;
            if response.changed() {
                state.drafts.insert(tab, text.clone());
            }
            let submit = std::mem::take(&mut state.submit_address);
            let (enter, escape) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::Enter),
                    i.key_pressed(egui::Key::Escape),
                )
            });
            if submit && (response.has_focus() || response.lost_focus()) {
                actions.push(Action::Navigate(text.clone()));
                state.drafts.remove(&tab);
                // Hand the keyboard back to the page.
                ui.memory_mut(|m| m.surrender_focus(id));
            } else if response.lost_focus() {
                if enter {
                    actions.push(Action::Navigate(text.clone()));
                    state.drafts.remove(&tab);
                } else if escape {
                    // Put the page's address back.
                    state.drafts.remove(&tab);
                }
            }
            if response.gained_focus() || focus_requested {
                // Select everything, so typing replaces the address.
                let mut edit_state = output.state.clone();
                edit_state
                    .cursor
                    .set_char_range(Some(CCursorRange::select_all_str(&text)));
                edit_state.store(ui.ctx(), id);
            }
            let (spinner_rect, _) = ui.allocate_exact_size(vec2(icon, icon), Sense::hover());
            if is_loading(webview) {
                Spinner::new()
                    .size(icon)
                    .color(t.color.loading_indicator)
                    .paint_at(ui, spinner_rect);
            }
            let url = webview.url();
            let saved = url
                .as_ref()
                .is_some_and(|u| library.bookmarks.contains(u.as_str()));
            library::star_button(
                ui,
                t,
                saved,
                library::can_bookmark(url.as_ref()),
                state,
                actions,
            );
            spinner_rect
        })
        .inner
    });
    state
        .regions
        .insert(first_inside, (frame.response.rect, Element::AddressBar));
    if is_loading(webview) {
        state.mark(frame.inner, Element::LoadingIndicator);
    }
}

/// The line under the toolbar.
pub fn bottom_border(ui: &Ui, t: &Tokens, rect: Rect, state: &mut ChromeState) {
    // At least a few points tall, so a thin line is still easy to click in edit mode.
    let pick_height = t.size.border_width.max(4.0);
    state.mark(
        Rect::from_min_max(pos2(rect.left(), rect.bottom() - pick_height), rect.max),
        Element::ToolbarBorder,
    );
    ui.painter().hline(
        rect.x_range(),
        rect.bottom() - t.size.border_width / 2.0,
        Stroke::new(t.size.border_width, t.color.toolbar_border),
    );
}

//! The design tokens: every colour, size, spacing, corner radius and font size the browser
//! chrome uses, by name.
//!
//! The tokens live in one JSON file (`theme/tokens.json`). Its shape mirrors the structs
//! below: one section per kind of token, one named value per token. A file may leave tokens
//! out (they keep their built-in value), but a name that does not exist is an error, so a
//! typo is reported instead of silently ignored.

use std::fmt;

use serde::{Deserialize, Serialize};

/// All tokens. The built-in values ([`Tokens::default`]) are the same as `theme/tokens.json`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Tokens {
    /// Which egui look to start from before the tokens are applied.
    pub base: Base,
    pub color: Colors,
    pub size: Sizes,
    pub spacing: Spacings,
    pub rounding: Roundings,
    pub font: Fonts,
    /// How the app background (see `src/backdrop.rs`) blends with the chrome.
    pub backdrop: Backdrops,
    /// Set (never saved) on the copy of the tokens used to draw the chrome while a
    /// background picture shows behind it, see `egui_style::over_backdrop`.
    #[serde(skip)]
    pub over_picture: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Base {
    #[default]
    Dark,
    Light,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Colors {
    /// Behind everything, visible where nothing else is drawn.
    pub window_background: Color,
    pub toolbar_background: Color,
    /// Line under the toolbar.
    pub toolbar_border: Color,
    /// Background of panels, popups and menus.
    pub panel_background: Color,
    pub text: Color,
    pub text_strong: Color,
    pub text_weak: Color,
    pub accent: Color,
    /// Selected text background.
    pub selection: Color,
    pub hyperlink: Color,
    pub warning: Color,
    pub error: Color,
    /// Buttons and other widgets at rest, under the pointer, and while pressed.
    pub widget_background: Color,
    pub widget_background_hover: Color,
    pub widget_background_active: Color,
    pub widget_border: Color,
    pub widget_border_hover: Color,
    /// Text fields, such as the address bar.
    pub input_background: Color,
    /// Address bar outline at rest, and while you are typing in it.
    pub address_bar_border: Color,
    pub address_bar_border_focus: Color,
    /// The strip that holds the tabs, above the toolbar.
    pub tab_strip_background: Color,
    /// A tab that is not selected, under the pointer, and the selected tab.
    pub tab_background: Color,
    pub tab_background_hover: Color,
    pub tab_background_active: Color,
    /// Tab titles for other tabs, and for the selected tab.
    pub tab_text: Color,
    pub tab_text_active: Color,
    /// Spinner shown while a page loads.
    pub loading_indicator: Color,
    /// Meters in the Usage window: the filled part, the empty track behind it, and the
    /// filled part once a limit is nearly reached.
    pub usage_meter: Color,
    pub usage_meter_track: Color,
    pub usage_meter_high: Color,
    /// The star in the address bar when the page is bookmarked.
    pub bookmark_star: Color,
    /// A row in the bookmarks or history list under the pointer.
    pub list_row_hover: Color,
    /// The app background: a gradient from top to bottom, shown on the new-tab page and
    /// behind the tabs. A picture backdrop is drawn over it.
    pub backdrop_top: Color,
    pub backdrop_bottom: Color,
    /// Laid over a picture backdrop so text on it stays readable (use the alpha digits).
    pub backdrop_dim: Color,
    /// Soft shadows under popups, menus and the selected tab.
    pub shadow: Color,
    /// The filled part of a download's progress bar.
    pub progress: Color,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            window_background: Color::rgb(0x1c, 0x1c, 0x1e),
            toolbar_background: Color::rgb(0x24, 0x24, 0x27),
            toolbar_border: Color::rgb(0x30, 0x30, 0x34),
            panel_background: Color::rgb(0x20, 0x20, 0x23),
            text: Color::rgb(0xdc, 0xdc, 0xdf),
            text_strong: Color::rgb(0xf4, 0xf4, 0xf5),
            text_weak: Color::rgb(0x8e, 0x8e, 0x94),
            accent: Color::rgb(0x7a, 0xa2, 0xe8),
            selection: Color::rgba(0x7a, 0xa2, 0xe8, 0x48),
            hyperlink: Color::rgb(0x7a, 0xa2, 0xe8),
            warning: Color::rgb(0xe8, 0xb0, 0x5a),
            error: Color::rgb(0xf0, 0x70, 0x70),
            widget_background: Color::rgb(0x2e, 0x2e, 0x32),
            widget_background_hover: Color::rgb(0x37, 0x37, 0x3c),
            widget_background_active: Color::rgb(0x42, 0x42, 0x48),
            widget_border: Color::rgba(0x00, 0x00, 0x00, 0x00),
            widget_border_hover: Color::rgb(0x48, 0x48, 0x4e),
            input_background: Color::rgb(0x18, 0x18, 0x1a),
            address_bar_border: Color::rgb(0x30, 0x30, 0x34),
            address_bar_border_focus: Color::rgb(0x7a, 0xa2, 0xe8),
            tab_strip_background: Color::rgb(0x1c, 0x1c, 0x1e),
            tab_background: Color::rgba(0x00, 0x00, 0x00, 0x00),
            tab_background_hover: Color::rgb(0x26, 0x26, 0x29),
            tab_background_active: Color::rgb(0x24, 0x24, 0x27),
            tab_text: Color::rgb(0x8e, 0x8e, 0x94),
            tab_text_active: Color::rgb(0xf4, 0xf4, 0xf5),
            loading_indicator: Color::rgb(0x7a, 0xa2, 0xe8),
            usage_meter: Color::rgb(0x7a, 0xa2, 0xe8),
            usage_meter_track: Color::rgb(0x2e, 0x2e, 0x32),
            usage_meter_high: Color::rgb(0xe8, 0xb0, 0x5a),
            bookmark_star: Color::rgb(0xf0, 0xc0, 0x50),
            list_row_hover: Color::rgb(0x2a, 0x2a, 0x2e),
            backdrop_top: Color::rgb(0x1c, 0x1c, 0x1e),
            backdrop_bottom: Color::rgb(0x1c, 0x1c, 0x1e),
            backdrop_dim: Color::rgba(0x1c, 0x1c, 0x1e, 0x4d),
            shadow: Color::rgba(0x00, 0x00, 0x00, 0x50),
            progress: Color::rgb(0x7a, 0xa2, 0xe8),
        }
    }
}

/// Sizes, in logical points (pixels at 100% display scaling).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Sizes {
    /// Full toolbar height, padding included.
    pub toolbar_height: f32,
    /// Width of borders and separator lines.
    pub border_width: f32,
    /// Smallest height of a button or other clickable widget.
    pub widget_min_height: f32,
    /// Size of checkboxes, radio buttons and similar icons.
    pub icon: f32,
    /// Height of the strip that holds the tabs.
    pub tab_strip_height: f32,
    /// Widest and narrowest a tab gets; tabs shrink towards the minimum as you open more.
    pub tab_max_width: f32,
    pub tab_min_width: f32,
    /// Width and height of the back, forward, reload, new-tab and close-tab buttons.
    pub nav_button: f32,
    /// Height of the address bar.
    pub address_bar_height: f32,
    /// Width of the Usage window, and the thickness of its meters.
    pub usage_window_width: f32,
    pub usage_meter_height: f32,
    /// Width of the bookmarks and history panel.
    pub library_panel_width: f32,
    /// How far soft shadows spread; 0 turns them off.
    pub shadow_blur: f32,
    /// Width of the Downloads panel.
    pub downloads_panel_width: f32,
    /// Tallest a preview gets in the Downloads panel.
    pub preview_height: f32,
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            toolbar_height: 42.0,
            border_width: 1.0,
            widget_min_height: 24.0,
            icon: 15.0,
            tab_strip_height: 34.0,
            tab_max_width: 220.0,
            tab_min_width: 72.0,
            nav_button: 30.0,
            address_bar_height: 30.0,
            usage_window_width: 320.0,
            usage_meter_height: 6.0,
            library_panel_width: 320.0,
            shadow_blur: 0.0,
            downloads_panel_width: 380.0,
            preview_height: 320.0,
        }
    }
}

/// Gaps and padding, in logical points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Spacings {
    /// Gap between neighbouring widgets, sideways and vertically.
    pub item_x: f32,
    pub item_y: f32,
    /// Space between the toolbar's edge and its contents.
    pub toolbar_padding_x: f32,
    pub toolbar_padding_y: f32,
    /// Space between a button's edge and its label.
    pub button_padding_x: f32,
    pub button_padding_y: f32,
    /// Inner margin of menus and popups.
    pub menu_padding: f32,
    /// Inner margin of floating windows.
    pub window_padding: f32,
    pub indent: f32,
    /// Gap between neighbouring tabs.
    pub tab_gap: f32,
    /// Space between a tab's edge and its title.
    pub tab_padding_x: f32,
    /// Space between the address bar's edge and the text in it.
    pub address_bar_padding_x: f32,
    /// Space inside a row of the bookmarks or history list, sideways and above/below.
    pub list_row_padding_x: f32,
    pub list_row_padding_y: f32,
}

impl Default for Spacings {
    fn default() -> Self {
        Self {
            item_x: 4.0,
            item_y: 6.0,
            toolbar_padding_x: 8.0,
            toolbar_padding_y: 6.0,
            button_padding_x: 8.0,
            button_padding_y: 4.0,
            menu_padding: 8.0,
            window_padding: 12.0,
            indent: 18.0,
            tab_gap: 1.0,
            tab_padding_x: 10.0,
            address_bar_padding_x: 12.0,
            list_row_padding_x: 10.0,
            list_row_padding_y: 7.0,
        }
    }
}

/// Corner radii, in logical points. 0 means square corners.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Roundings {
    pub toolbar: f32,
    pub widget: f32,
    pub menu: f32,
    pub window: f32,
    pub tab: f32,
    pub address_bar: f32,
    /// Rows in the bookmarks and history list.
    pub list_row: f32,
}

impl Default for Roundings {
    fn default() -> Self {
        Self {
            toolbar: 0.0,
            widget: 4.0,
            menu: 6.0,
            window: 6.0,
            tab: 6.0,
            address_bar: 6.0,
            list_row: 4.0,
        }
    }
}

/// Font sizes, in logical points.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Fonts {
    pub body: f32,
    pub small: f32,
    pub button: f32,
    pub heading: f32,
    pub monospace: f32,
    /// Symbols on the back, forward and reload buttons.
    pub icon: f32,
}

impl Default for Fonts {
    fn default() -> Self {
        Self {
            body: 14.0,
            small: 12.0,
            button: 14.0,
            heading: 18.0,
            monospace: 13.0,
            icon: 16.0,
        }
    }
}

/// How a backdrop (the app background picture or gradient) blends with the chrome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Backdrops {
    /// How solid the tab strip and toolbar are over a backdrop picture: 1 hides the
    /// picture behind them, 0 (the default) makes them fully see-through.
    pub chrome_opacity: f32,
    /// How solid the backdrop behind each toolbar button, tab and the address bar is over
    /// a backdrop picture (its colour is `color.widget_background`): 0 shows only the
    /// picture, 1 is the solid widget colour.
    pub element_opacity: f32,
    /// Softens a backdrop picture. It is applied once, when the picture loads, by keeping
    /// a smaller copy, so it costs nothing while drawing.
    pub blur: f32,
}

impl Default for Backdrops {
    fn default() -> Self {
        Self {
            chrome_opacity: 0.0,
            element_opacity: 0.5,
            blur: 0.0,
        }
    }
}

impl Tokens {
    /// Parse a tokens file and check every value is in range.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let tokens: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        tokens.validate()?;
        Ok(tokens)
    }

    /// Every number token with its name and allowed range (`min..=max`), for range checks
    /// now and for a visual editor later.
    pub fn numbers(&self) -> [NumberToken; 45] {
        let (s, p, r, f) = (&self.size, &self.spacing, &self.rounding, &self.font);
        let b = &self.backdrop;
        let n = |name, value, min, max| NumberToken {
            name,
            value,
            min,
            max,
        };
        [
            n("size.toolbar_height", s.toolbar_height, 0.0, 400.0),
            n("size.border_width", s.border_width, 0.0, 20.0),
            n("size.widget_min_height", s.widget_min_height, 0.0, 200.0),
            n("size.icon", s.icon, 0.0, 100.0),
            n("size.tab_strip_height", s.tab_strip_height, 0.0, 400.0),
            n("size.tab_max_width", s.tab_max_width, 20.0, 2000.0),
            n("size.tab_min_width", s.tab_min_width, 20.0, 2000.0),
            n("size.nav_button", s.nav_button, 8.0, 200.0),
            n("size.address_bar_height", s.address_bar_height, 8.0, 200.0),
            n(
                "size.usage_window_width",
                s.usage_window_width,
                200.0,
                2000.0,
            ),
            n("size.usage_meter_height", s.usage_meter_height, 1.0, 40.0),
            n(
                "size.library_panel_width",
                s.library_panel_width,
                100.0,
                2000.0,
            ),
            n("size.shadow_blur", s.shadow_blur, 0.0, 100.0),
            n(
                "size.downloads_panel_width",
                s.downloads_panel_width,
                200.0,
                2000.0,
            ),
            n("size.preview_height", s.preview_height, 60.0, 2000.0),
            n("spacing.item_x", p.item_x, 0.0, 100.0),
            n("spacing.item_y", p.item_y, 0.0, 100.0),
            // Margins and radii end up in egui types that hold whole numbers up to 127 / 255.
            n("spacing.toolbar_padding_x", p.toolbar_padding_x, 0.0, 127.0),
            n("spacing.toolbar_padding_y", p.toolbar_padding_y, 0.0, 127.0),
            n("spacing.button_padding_x", p.button_padding_x, 0.0, 100.0),
            n("spacing.button_padding_y", p.button_padding_y, 0.0, 100.0),
            n("spacing.menu_padding", p.menu_padding, 0.0, 127.0),
            n("spacing.window_padding", p.window_padding, 0.0, 127.0),
            n("spacing.indent", p.indent, 0.0, 200.0),
            n("spacing.tab_gap", p.tab_gap, 0.0, 100.0),
            n("spacing.tab_padding_x", p.tab_padding_x, 0.0, 100.0),
            n(
                "spacing.address_bar_padding_x",
                p.address_bar_padding_x,
                0.0,
                127.0,
            ),
            n(
                "spacing.list_row_padding_x",
                p.list_row_padding_x,
                0.0,
                100.0,
            ),
            n(
                "spacing.list_row_padding_y",
                p.list_row_padding_y,
                0.0,
                100.0,
            ),
            n("rounding.toolbar", r.toolbar, 0.0, 255.0),
            n("rounding.widget", r.widget, 0.0, 255.0),
            n("rounding.menu", r.menu, 0.0, 255.0),
            n("rounding.window", r.window, 0.0, 255.0),
            n("rounding.tab", r.tab, 0.0, 255.0),
            n("rounding.address_bar", r.address_bar, 0.0, 255.0),
            n("rounding.list_row", r.list_row, 0.0, 255.0),
            // Text smaller than 4 points is unreadable.
            n("font.body", f.body, 4.0, 200.0),
            n("font.small", f.small, 4.0, 200.0),
            n("font.button", f.button, 4.0, 200.0),
            n("font.heading", f.heading, 4.0, 200.0),
            n("font.monospace", f.monospace, 4.0, 200.0),
            n("font.icon", f.icon, 4.0, 200.0),
            n("backdrop.chrome_opacity", b.chrome_opacity, 0.0, 1.0),
            n("backdrop.element_opacity", b.element_opacity, 0.0, 1.0),
            n("backdrop.blur", b.blur, 0.0, 64.0),
        ]
    }

    fn validate(&self) -> Result<(), String> {
        for t in self.numbers() {
            if !(t.min..=t.max).contains(&t.value) {
                return Err(format!(
                    "{} is {}, but it must be between {} and {}",
                    t.name, t.value, t.min, t.max
                ));
            }
        }
        if self.size.tab_min_width > self.size.tab_max_width {
            return Err(format!(
                "size.tab_min_width ({}) must not be bigger than size.tab_max_width ({})",
                self.size.tab_min_width, self.size.tab_max_width
            ));
        }
        Ok(())
    }
}

/// The value of one token, as read or written by name (see [`Tokens::get`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TokenValue {
    Color(Color),
    Number(f32),
}

impl Tokens {
    /// Every token name, such as `"color.accent"` or `"size.toolbar_height"`, in file order.
    pub fn names() -> Vec<String> {
        let mut names = Vec::new();
        if let Ok(serde_json::Value::Object(sections)) = serde_json::to_value(Self::default()) {
            for (section, value) in sections {
                if let serde_json::Value::Object(tokens) = value {
                    names.extend(tokens.keys().map(|token| format!("{section}.{token}")));
                }
            }
        }
        names
    }

    /// Read one token by name, such as `"color.accent"`.
    pub fn get(&self, name: &str) -> Option<TokenValue> {
        let value = serde_json::to_value(self).ok()?;
        let value = value.pointer(&pointer(name)?)?;
        match value {
            serde_json::Value::String(text) => Color::parse(text).ok().map(TokenValue::Color),
            serde_json::Value::Number(n) => n.as_f64().map(|n| TokenValue::Number(n as f32)),
            _ => None,
        }
    }

    /// Change one token by name. The new set of tokens is checked like a file would be;
    /// if it is not valid, nothing changes and the error says why.
    pub fn set(&mut self, name: &str, value: TokenValue) -> Result<(), String> {
        let mut json = serde_json::to_value(&*self).map_err(|e| e.to_string())?;
        let slot = pointer(name)
            .and_then(|p| json.pointer_mut(&p))
            .ok_or_else(|| format!("there is no token called {name}"))?;
        *slot = match value {
            TokenValue::Color(color) => serde_json::Value::String(color.to_string()),
            TokenValue::Number(n) => serde_json::json!(n),
        };
        let tokens: Self = serde_json::from_value(json).map_err(|e| e.to_string())?;
        tokens.validate()?;
        *self = tokens;
        Ok(())
    }

    /// The allowed range of a number token.
    pub fn range(&self, name: &str) -> Option<std::ops::RangeInclusive<f32>> {
        self.numbers()
            .into_iter()
            .find(|t| t.name == name)
            .map(|t| t.min..=t.max)
    }

    /// The tokens as the text of a tokens file.
    pub fn to_file_text(&self) -> String {
        serde_json::to_string_pretty(self).expect("tokens always serialise") + "\n"
    }
}

/// `"color.accent"` -> `"/color/accent"`, for looking a token up in JSON.
fn pointer(name: &str) -> Option<String> {
    let (section, token) = name.split_once('.')?;
    Some(format!("/{section}/{token}"))
}

/// One number token, as listed by [`Tokens::numbers`].
#[derive(Debug, Clone, Copy)]
pub struct NumberToken {
    pub name: &'static str,
    pub value: f32,
    pub min: f32,
    pub max: f32,
}

/// A colour written as `"#rrggbb"`, or `"#rrggbbaa"` with transparency (00 = see-through).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
    pub a: u8,
}

impl Color {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self::rgba(r, g, b, 255)
    }

    pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let bad = || {
            format!(
                "\"{text}\" is not a colour; write it as \"#rrggbb\" or \"#rrggbbaa\", like \"#1e90ff\""
            )
        };
        let hex = text.strip_prefix('#').ok_or_else(bad)?;
        if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad());
        }
        let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).map_err(|_| bad());
        let a = if hex.len() == 8 { byte(6)? } else { 255 };
        Ok(Self::rgba(byte(0)?, byte(2)?, byte(4)?, a))
    }
}

impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "#{:02x}{:02x}{:02x}", self.r, self.g, self.b)?;
        if self.a != 255 {
            write!(f, "{:02x}", self.a)?;
        }
        Ok(())
    }
}

impl Serialize for Color {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Color {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        Self::parse(&text).map_err(serde::de::Error::custom)
    }
}

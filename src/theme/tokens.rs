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
    /// Text fields (such as a future address bar).
    pub input_background: Color,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            window_background: Color::rgb(0x16, 0x16, 0x1b),
            toolbar_background: Color::rgb(0x20, 0x20, 0x27),
            toolbar_border: Color::rgb(0x34, 0x34, 0x3f),
            panel_background: Color::rgb(0x1b, 0x1b, 0x21),
            text: Color::rgb(0xd4, 0xd4, 0xdc),
            text_strong: Color::rgb(0xff, 0xff, 0xff),
            text_weak: Color::rgb(0x8b, 0x8b, 0x99),
            accent: Color::rgb(0x7c, 0x9c, 0xff),
            selection: Color::rgba(0x7c, 0x9c, 0xff, 0x55),
            hyperlink: Color::rgb(0x7c, 0xb7, 0xff),
            warning: Color::rgb(0xff, 0xb4, 0x54),
            error: Color::rgb(0xff, 0x6b, 0x6b),
            widget_background: Color::rgb(0x2c, 0x2c, 0x35),
            widget_background_hover: Color::rgb(0x38, 0x38, 0x44),
            widget_background_active: Color::rgb(0x45, 0x45, 0x54),
            widget_border: Color::rgba(0, 0, 0, 0),
            widget_border_hover: Color::rgb(0x5a, 0x5a, 0x6a),
            input_background: Color::rgb(0x12, 0x12, 0x16),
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
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            toolbar_height: 36.0,
            border_width: 1.0,
            widget_min_height: 22.0,
            icon: 14.0,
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
}

impl Default for Spacings {
    fn default() -> Self {
        Self {
            item_x: 8.0,
            item_y: 4.0,
            toolbar_padding_x: 10.0,
            toolbar_padding_y: 6.0,
            button_padding_x: 6.0,
            button_padding_y: 3.0,
            menu_padding: 6.0,
            window_padding: 8.0,
            indent: 18.0,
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
}

impl Default for Roundings {
    fn default() -> Self {
        Self {
            toolbar: 0.0,
            widget: 6.0,
            menu: 6.0,
            window: 8.0,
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
}

impl Default for Fonts {
    fn default() -> Self {
        Self {
            body: 14.0,
            small: 11.0,
            button: 14.0,
            heading: 18.0,
            monospace: 13.0,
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
    pub fn numbers(&self) -> [NumberToken; 22] {
        let (s, p, r, f) = (&self.size, &self.spacing, &self.rounding, &self.font);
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
            n("rounding.toolbar", r.toolbar, 0.0, 255.0),
            n("rounding.widget", r.widget, 0.0, 255.0),
            n("rounding.menu", r.menu, 0.0, 255.0),
            n("rounding.window", r.window, 0.0, 255.0),
            // Text smaller than 4 points is unreadable.
            n("font.body", f.body, 4.0, 200.0),
            n("font.small", f.small, 4.0, 200.0),
            n("font.button", f.button, 4.0, 200.0),
            n("font.heading", f.heading, 4.0, 200.0),
            n("font.monospace", f.monospace, 4.0, 200.0),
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
        Ok(())
    }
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

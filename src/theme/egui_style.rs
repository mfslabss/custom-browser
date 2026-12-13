//! Turn [`Tokens`] into an egui [`Style`]. This is the only place that knows how token names
//! map onto egui's own style fields.

use egui::{
    Color32, CornerRadius, FontFamily, FontId, Margin, Stroke, Style, TextStyle, Theme, Visuals,
    vec2,
};

use super::tokens::{Base, Color, Tokens};

impl From<Color> for Color32 {
    fn from(c: Color) -> Self {
        Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
    }
}

/// Install the tokens as egui's style, for both its dark and light modes.
pub fn apply(ctx: &egui::Context, tokens: &Tokens) {
    let style = to_style(tokens);
    ctx.set_style_of(Theme::Dark, style.clone());
    ctx.set_style_of(Theme::Light, style);
}

/// Build a complete egui style from the tokens. Anything the tokens do not cover keeps
/// egui's own value for the chosen base look.
pub fn to_style(t: &Tokens) -> Style {
    let c = &t.color;
    let col = |c: Color| Color32::from(c);
    let border = t.size.border_width;
    let widget_radius = radius(t.rounding.widget);

    let mut visuals = match t.base {
        Base::Dark => Visuals::dark(),
        Base::Light => Visuals::light(),
    };
    visuals.override_text_color = None;
    visuals.weak_text_color = Some(col(c.text_weak));
    visuals.hyperlink_color = col(c.hyperlink);
    visuals.warn_fg_color = col(c.warning);
    visuals.error_fg_color = col(c.error);
    visuals.extreme_bg_color = col(c.input_background);
    visuals.faint_bg_color = col(c.panel_background);
    visuals.panel_fill = col(c.panel_background);
    visuals.window_fill = col(c.panel_background);
    visuals.window_stroke = Stroke::new(border, col(c.toolbar_border));
    visuals.window_corner_radius = radius(t.rounding.window);
    visuals.menu_corner_radius = radius(t.rounding.menu);
    visuals.selection.bg_fill = col(c.selection);
    visuals.selection.stroke = Stroke::new(border, col(c.accent));

    let w = &mut visuals.widgets;
    // Labels, separators and other things you cannot click.
    w.noninteractive.bg_fill = col(c.panel_background);
    w.noninteractive.weak_bg_fill = col(c.panel_background);
    w.noninteractive.bg_stroke = Stroke::new(border, col(c.toolbar_border));
    w.noninteractive.fg_stroke = Stroke::new(border, col(c.text));
    w.noninteractive.corner_radius = widget_radius;
    // Buttons and other clickable widgets: at rest, under the pointer, pressed, menu open.
    for (state, bg, stroke, text) in [
        (
            &mut w.inactive,
            c.widget_background,
            c.widget_border,
            c.text,
        ),
        (
            &mut w.hovered,
            c.widget_background_hover,
            c.widget_border_hover,
            c.text_strong,
        ),
        (
            &mut w.active,
            c.widget_background_active,
            c.accent,
            c.text_strong,
        ),
        (
            &mut w.open,
            c.widget_background_active,
            c.widget_border_hover,
            c.text_strong,
        ),
    ] {
        state.bg_fill = col(bg);
        state.weak_bg_fill = col(bg);
        state.bg_stroke = Stroke::new(border, col(stroke));
        state.fg_stroke = Stroke::new(border, col(text));
        state.corner_radius = widget_radius;
    }

    let mut style = Style {
        visuals,
        ..Style::default()
    };

    let s = &mut style.spacing;
    let p = &t.spacing;
    s.item_spacing = vec2(p.item_x, p.item_y);
    s.button_padding = vec2(p.button_padding_x, p.button_padding_y);
    s.menu_margin = Margin::same(margin(p.menu_padding));
    s.window_margin = Margin::same(margin(p.window_padding));
    s.indent = p.indent;
    s.interact_size.y = t.size.widget_min_height;
    s.icon_width = t.size.icon;
    s.icon_width_inner = t.size.icon * 0.5;

    let f = &t.font;
    style.text_styles = [
        (
            TextStyle::Small,
            FontId::new(f.small, FontFamily::Proportional),
        ),
        (
            TextStyle::Body,
            FontId::new(f.body, FontFamily::Proportional),
        ),
        (
            TextStyle::Button,
            FontId::new(f.button, FontFamily::Proportional),
        ),
        (
            TextStyle::Heading,
            FontId::new(f.heading, FontFamily::Proportional),
        ),
        (
            TextStyle::Monospace,
            FontId::new(f.monospace, FontFamily::Monospace),
        ),
    ]
    .into();

    style
}

/// The toolbar's frame: background, padding, corners. Its height is set on the panel.
pub fn toolbar_frame(t: &Tokens) -> egui::Frame {
    egui::Frame::new()
        .fill(t.color.toolbar_background.into())
        .inner_margin(Margin::symmetric(
            margin(t.spacing.toolbar_padding_x),
            margin(t.spacing.toolbar_padding_y),
        ))
        .corner_radius(radius(t.rounding.toolbar))
}

/// The strip above the toolbar that holds the tabs. Tabs sit on its bottom edge.
pub fn tab_strip_frame(t: &Tokens) -> egui::Frame {
    egui::Frame::new()
        .fill(t.color.tab_strip_background.into())
        .inner_margin(Margin {
            left: margin(t.spacing.toolbar_padding_x),
            right: margin(t.spacing.toolbar_padding_x),
            top: margin(t.spacing.toolbar_padding_y),
            bottom: 0,
        })
}

/// Background and text colour of one tab.
pub fn tab_colors(t: &Tokens, selected: bool, hovered: bool) -> (Color32, Color32) {
    let c = &t.color;
    match (selected, hovered) {
        (true, _) => (c.tab_background_active.into(), c.tab_text_active.into()),
        (false, true) => (c.tab_background_hover.into(), c.tab_text_active.into()),
        (false, false) => (c.tab_background.into(), c.tab_text.into()),
    }
}

/// Corners of a tab: rounded on top, square where it meets the toolbar.
pub fn tab_corners(t: &Tokens) -> CornerRadius {
    let r = radius(t.rounding.tab);
    CornerRadius {
        nw: r.nw,
        ne: r.ne,
        sw: 0,
        se: 0,
    }
}

/// The address bar's frame. Its outline turns to the focus colour while you type in it.
pub fn address_bar_frame(t: &Tokens, focused: bool) -> egui::Frame {
    let border = if focused {
        t.color.address_bar_border_focus
    } else {
        t.color.address_bar_border
    };
    egui::Frame::new()
        .fill(t.color.input_background.into())
        .stroke(Stroke::new(t.size.border_width, Color32::from(border)))
        .corner_radius(radius(t.rounding.address_bar))
        .inner_margin(Margin::symmetric(
            margin(t.spacing.address_bar_padding_x),
            0,
        ))
}

/// A strip under the toolbar for messages such as a broken tokens file. It uses the panel
/// background so error-coloured text stays readable whatever the toolbar colour is.
pub fn banner_frame(t: &Tokens) -> egui::Frame {
    toolbar_frame(t)
        .fill(t.color.panel_background.into())
        .corner_radius(CornerRadius::ZERO)
}

/// The bookmarks and history panel at the side of the page.
pub fn library_panel_frame(t: &Tokens) -> egui::Frame {
    egui::Frame::new()
        .fill(t.color.panel_background.into())
        .inner_margin(Margin::same(margin(t.spacing.menu_padding)))
}

/// The colour drawn behind everything, ready for a wgpu clear. An sRGB surface expects
/// linear light; any other surface takes the stored (gamma) values as they are.
pub fn clear_color(t: &Tokens, srgb_surface: bool) -> wgpu::Color {
    let c = Color32::from(t.color.window_background);
    let [r, g, b, a] = if srgb_surface {
        egui::Rgba::from(c).to_array()
    } else {
        c.to_normalized_gamma_f32()
    };
    wgpu::Color {
        r: r.into(),
        g: g.into(),
        b: b.into(),
        a: a.into(),
    }
}

// Tokens are validated to fit these ranges, so the conversions cannot overflow.
pub fn radius(points: f32) -> CornerRadius {
    CornerRadius::same(points.round() as u8)
}

fn margin(points: f32) -> i8 {
    points.round() as i8
}

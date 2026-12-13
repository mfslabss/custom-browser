//! Turn [`Tokens`] into an egui [`Style`]. This is the only place that knows how token names
//! map onto egui's own style fields.

use egui::{
    Color32, CornerRadius, FontFamily, FontId, Margin, Shadow, Stroke, Style, TextStyle, Theme,
    Visuals, vec2,
};

use super::tokens::{Base, Color, Tokens};

impl From<Color> for Color32 {
    fn from(c: Color) -> Self {
        Color32::from_rgba_unmultiplied(c.r, c.g, c.b, c.a)
    }
}

/// Install the tokens as egui's style, for both its dark and light modes.
pub fn apply(ctx: &egui::Context, tokens: &Tokens) {
    let mut style = to_style(tokens);
    crate::fonts::apply_to_style(&mut style);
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
    visuals.text_cursor.stroke = Stroke::new(2.0, col(c.accent));
    visuals.popup_shadow = shadow(t, 4.0, 1.0);
    visuals.window_shadow = shadow(t, 8.0, 1.5);
    visuals.collapsing_header_frame = false;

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
        state.expansion = 0.0;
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
    s.icon_spacing = p.item_x;
    s.scroll.bar_width = 6.0;
    s.scroll.floating = true;
    // Hover and press fades: short, and egui only redraws while one is running.
    style.animation_time = 0.12;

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

/// Whether the soft effects are on: shadows, the address bar's focus glow and curved
/// folder-style tabs. `size.shadow_blur` 0 (the plain default look) turns them all off.
pub fn effects(t: &Tokens) -> bool {
    t.size.shadow_blur > 0.0
}

/// A soft shadow from the `shadow` colour and `shadow_blur` size, dropped `drop` points down.
/// `scale` widens it for bigger things such as floating windows.
pub fn shadow(t: &Tokens, drop: f32, scale: f32) -> Shadow {
    let blur = (t.size.shadow_blur * scale).round().clamp(0.0, 255.0) as u8;
    if blur == 0 {
        return Shadow::NONE;
    }
    Shadow {
        offset: [0, drop.round() as i8],
        blur,
        spread: 0,
        color: t.color.shadow.into(),
    }
}

/// A colour with its see-through amount scaled by `amount` (0 to 1).
fn faded(c: Color, amount: f32) -> Color {
    Color {
        a: (f32::from(c.a) * amount.clamp(0.0, 1.0)).round() as u8,
        ..c
    }
}

/// The colour behind a toolbar button, tab or the address bar while a picture shows: the
/// widget colour, made see-through by `backdrop.element_opacity`.
pub fn element_backdrop(t: &Tokens) -> Color32 {
    faded(t.color.widget_background, t.backdrop.element_opacity).into()
}

/// The tokens to draw the chrome with while a backdrop picture shows behind it: the tab
/// strip and toolbar become see-through by `backdrop.chrome_opacity` (fully, by default),
/// and each element on them (tabs, buttons, address bar) gets its own translucent backdrop
/// of `backdrop.element_opacity`, so they stay easy to see over any picture. Everything
/// else is unchanged, so panels and text stay readable.
pub fn over_backdrop(t: &Tokens) -> Tokens {
    let mut t = t.clone();
    t.over_picture = true;
    let (chrome, element) = (t.backdrop.chrome_opacity, t.backdrop.element_opacity);
    t.color.tab_strip_background = faded(t.color.tab_strip_background, chrome);
    t.color.toolbar_background = faded(t.color.toolbar_background, chrome);
    t.color.tab_background = faded(t.color.widget_background, element);
    t.color.tab_background_active =
        faded(t.color.tab_background_active, chrome.max(element + 0.25));
    t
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
    let (background, text): (Color32, Color32) = match (selected, hovered) {
        (true, _) => (c.tab_background_active.into(), c.tab_text_active.into()),
        (false, true) => (c.tab_background_hover.into(), c.tab_text_active.into()),
        (false, false) => (c.tab_background.into(), c.tab_text.into()),
    };
    // A font colour chosen in the Fonts tab wins over the theme's tab text.
    (background, crate::fonts::text_override().unwrap_or(text))
}

/// Paint a tab's shape: rounded on top, and for the selected tab small outward curves at
/// the bottom corners so it flows into the toolbar below, like a folder tab.
pub fn paint_tab(
    painter: &egui::Painter,
    t: &Tokens,
    rect: egui::Rect,
    fill: Color32,
    flare: bool,
) {
    if fill.a() == 0 {
        return;
    }
    painter.rect_filled(rect, tab_corners(t), fill);
    let r = t.rounding.tab.min(rect.height() / 2.0).min(12.0);
    // The curves are one of the soft effects that `size.shadow_blur` 0 turns off.
    if !flare || r < 1.0 || t.size.shadow_blur <= 0.0 {
        return;
    }
    // Each curve is a fan of triangles from the bottom corner, filling the space between
    // the tab's side and a quarter circle: only convex pieces, so it blends correctly even
    // when the colour is see-through.
    let bottom = rect.bottom();
    for (corner_x, side) in [(rect.left(), -1.0f32), (rect.right(), 1.0f32)] {
        let center = egui::pos2(corner_x + side * r, bottom - r);
        let corner = egui::pos2(corner_x, bottom);
        let mut mesh = egui::Mesh::default();
        mesh.colored_vertex(corner, fill);
        const STEPS: u32 = 8;
        for i in 0..=STEPS {
            let a = std::f32::consts::FRAC_PI_2 * i as f32 / STEPS as f32;
            // From the tab's side (level with the circle's centre) down to the bottom edge.
            let p = egui::pos2(center.x - side * r * a.cos(), center.y + r * a.sin());
            mesh.colored_vertex(p, fill);
        }
        for i in 1..=STEPS {
            mesh.add_triangle(0, i, i + 1);
        }
        painter.add(mesh);
    }
}

/// Background of a toolbar icon button: clear at rest, fading in under the pointer
/// (`hover` goes from 0 to 1), darker while pressed, tinted while its panel is open.
pub fn icon_button_fill(t: &Tokens, hover: f32, pressed: bool, selected: bool) -> Color32 {
    let c = &t.color;
    if pressed {
        return c.widget_background_active.into();
    }
    let base = if t.over_picture {
        element_backdrop(t)
    } else {
        Color32::TRANSPARENT
    };
    let rest = if selected {
        lerp_color(base, Color32::from(c.accent).gamma_multiply(0.18), 0.6)
    } else {
        base
    };
    lerp_color(rest, c.widget_background_hover.into(), hover)
}

/// Colour of a toolbar icon.
pub fn icon_color(t: &Tokens, hover: f32, enabled: bool, selected: bool) -> Color32 {
    let c = &t.color;
    if !enabled {
        return Color32::from(c.text_weak).gamma_multiply(0.5);
    }
    if selected {
        return c.accent.into();
    }
    lerp_color(c.text.into(), c.text_strong.into(), hover)
}

/// Mix two colours: `amount` 0 is `a`, 1 is `b`.
pub fn lerp_color(a: Color32, b: Color32, amount: f32) -> Color32 {
    let amount = amount.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * amount).round() as u8;
    Color32::from_rgba_premultiplied(
        mix(a.r(), b.r()),
        mix(a.g(), b.g()),
        mix(a.b(), b.b()),
        mix(a.a(), b.a()),
    )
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
    // While typing, a soft glow in the focus colour rings the bar.
    let glow = if focused && t.size.shadow_blur > 0.0 {
        Shadow {
            offset: [0, 0],
            blur: 8,
            spread: 1,
            color: Color32::from(t.color.address_bar_border_focus).gamma_multiply(0.35),
        }
    } else {
        Shadow::NONE
    };
    let fill = if t.over_picture && !focused {
        // Over a picture the bar gets its own translucent backdrop, a little more solid
        // than the buttons because you read text in it.
        faded(
            t.color.input_background,
            (t.backdrop.element_opacity + 0.2).min(1.0),
        )
        .into()
    } else {
        Color32::from(t.color.input_background)
    };
    egui::Frame::new()
        .fill(fill)
        .stroke(Stroke::new(t.size.border_width, Color32::from(border)))
        .corner_radius(radius(t.rounding.address_bar))
        .shadow(glow)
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

/// A side panel such as Plugins: the panel background, roomy padding, and a thin line on
/// its edge.
pub fn side_panel_frame(t: &Tokens) -> egui::Frame {
    egui::Frame::new()
        .fill(t.color.panel_background.into())
        .inner_margin(Margin::same(margin(t.spacing.window_padding)))
        .stroke(Stroke::new(
            t.size.border_width,
            Color32::from(t.color.toolbar_border),
        ))
}

/// A card in a panel list, such as a plugin: an outlined surface with rounded corners,
/// a shade lighter than the panel, so its buttons still stand out.
pub fn card_frame(t: &Tokens) -> egui::Frame {
    let panel = Color32::from(t.color.panel_background);
    egui::Frame::new()
        .fill(lerp_color(panel, t.color.toolbar_background.into(), 0.5))
        .stroke(Stroke::new(
            t.size.border_width,
            Color32::from(t.color.toolbar_border),
        ))
        .corner_radius(radius(t.rounding.window))
        .inner_margin(Margin::same(margin(t.spacing.window_padding)))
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

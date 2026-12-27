use eframe::egui::{self, Color32, CornerRadius, Stroke, vec2};

/// The few colours the interface is allowed to use. Greys stay neutral so they
/// do not change how the artwork's colours look.
pub struct Theme {
    /// Around the canvas, and the inside of buttons.
    pub back: Color32,
    pub panel: Color32,
    pub hover: Color32,
    pub line: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub accent: Color32,
}

const DARK: Theme = Theme {
    back: Color32::from_rgb(0x1e, 0x1e, 0x21),
    panel: Color32::from_rgb(0x2c, 0x2c, 0x30),
    hover: Color32::from_rgb(0x3d, 0x3d, 0x43),
    line: Color32::from_rgb(0x10, 0x10, 0x12),
    text: Color32::from_rgb(0xe8, 0xe6, 0xe1),
    dim: Color32::from_rgb(0xa2, 0xa1, 0xa6),
    accent: Color32::from_rgb(0xff, 0xcd, 0x75),
};

const LIGHT: Theme = Theme {
    back: Color32::from_rgb(0xf6, 0xf6, 0xf4),
    panel: Color32::from_rgb(0xe4, 0xe4, 0xe1),
    hover: Color32::from_rgb(0xd2, 0xd2, 0xce),
    line: Color32::from_rgb(0x8e, 0x8e, 0x8b),
    text: Color32::from_rgb(0x20, 0x20, 0x24),
    dim: Color32::from_rgb(0x56, 0x56, 0x5b),
    accent: Color32::from_rgb(0x9c, 0x42, 0x10),
};

pub fn theme(dark: bool) -> &'static Theme {
    if dark { &DARK } else { &LIGHT }
}

/// Makes egui look like this app: square corners, no shadows, no motion.
pub fn apply(ctx: &egui::Context, dark: bool) {
    let t = theme(dark);
    ctx.set_theme(if dark { egui::Theme::Dark } else { egui::Theme::Light });
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = t.panel;
        v.window_fill = t.panel;
        v.extreme_bg_color = t.back;
        v.override_text_color = Some(t.text);
        v.window_stroke = Stroke::new(2.0, t.line);
        v.window_shadow = egui::Shadow::NONE;
        v.popup_shadow = egui::Shadow::NONE;
        v.window_corner_radius = CornerRadius::ZERO;
        v.menu_corner_radius = CornerRadius::ZERO;
        v.selection.bg_fill = t.hover;
        v.selection.stroke = Stroke::new(2.0, t.accent);
        let w = &mut v.widgets;
        for (state, fill) in [
            (&mut w.noninteractive, t.panel),
            (&mut w.inactive, t.back),
            (&mut w.hovered, t.hover),
            (&mut w.active, t.hover),
            (&mut w.open, t.hover),
        ] {
            state.corner_radius = CornerRadius::ZERO;
            state.expansion = 0.0;
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = Stroke::new(2.0, t.line);
            state.fg_stroke = Stroke::new(2.0, t.text);
        }
        s.spacing.item_spacing = vec2(8.0, 8.0);
        s.spacing.button_padding = vec2(8.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        s.animation_time = 0.0;
    });
}

use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke};
use std::sync::Arc;

pub const PAGE: Color32 = Color32::from_rgb(0x0d, 0x0e, 0x11);
pub const BAR: Color32 = Color32::from_rgb(0x12, 0x13, 0x17);
pub const SURFACE: Color32 = Color32::from_rgb(0x17, 0x19, 0x1e);
pub const RAISED: Color32 = Color32::from_rgb(0x20, 0x22, 0x28);
pub const GRID: Color32 = Color32::from_rgb(0x29, 0x2c, 0x33);
pub const AXIS: Color32 = Color32::from_rgb(0x43, 0x47, 0x50);
pub const INK: Color32 = Color32::from_rgb(0xf0, 0xf1, 0xf4);
pub const MUTED: Color32 = Color32::from_rgb(0x98, 0x9d, 0xa8);

pub fn accent() -> Color32 {
    Color32::from_rgb(0xf0, 0xbf, 0x4c)
}

pub fn on_accent() -> Color32 {
    Color32::from_rgb(0x1c, 0x14, 0x03)
}

fn paint_selection(s: &mut egui::Style) {
    s.visuals.selection.bg_fill = accent().gamma_multiply(0.35);
    s.visuals.selection.stroke = Stroke::new(1.0, accent());
}

/// The other side of any comparison: the enemy team, losses, weak sides.
pub const FOE: Color32 = Color32::from_rgb(0x8d, 0x94, 0xa3);
pub const GOOD: Color32 = Color32::from_rgb(0x0a, 0xac, 0x23);
pub const WARNING: Color32 = Color32::from_rgb(0xfb, 0xb3, 0x15);
pub const CRITICAL: Color32 = Color32::from_rgb(0xdc, 0x3c, 0x3d);
/// The light blue of lanes on the League minimap.
pub const LANE: Color32 = Color32::from_rgb(0x4d, 0xc4, 0xe0);

pub mod icon {
    pub const LIVE: &str = "\u{E7FC}";
    pub const EXPLORE: &str = "\u{E721}";
    pub const RIFT: &str = "\u{E707}";
    pub const ARAM: &str = "\u{E9CA}";
    pub const ARENA: &str = "\u{E945}";
    pub const STATS: &str = "\u{E9D2}";
    pub const OVERALL: &str = "\u{E80F}";
    pub const MATCHES: &str = "\u{E81C}";
    pub const CHAMPIONS: &str = "\u{E716}";
    pub const LANES: &str = "\u{E81E}";
    pub const SETTINGS: &str = "\u{E713}";
    pub const GENERAL: &str = "\u{E9E9}";
    pub const SOURCES: &str = "\u{E774}";
    pub const STORAGE: &str = "\u{EDA2}";
    pub const CHECK: &str = "\u{E73E}";
    pub const EDIT: &str = "\u{E70F}";
    pub const LEFT: &str = "\u{E76B}";
    pub const RIGHT: &str = "\u{E76C}";
    pub const UP: &str = "\u{E70E}";
    pub const DOWN: &str = "\u{E70D}";
    pub const HIDE: &str = "\u{E711}";
}

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn bold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("bold".into()))
}

pub fn icons(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("icons".into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    for (family, files) in [
        (FontFamily::Proportional, ["segoeui.ttf", "arial.ttf"]),
        (FontFamily::Name("bold".into()), ["seguisb.ttf", "arialbd.ttf"]),
        (FontFamily::Name("icons".into()), ["SegoeIcons.ttf", "segmdl2.ttf"]),
    ] {
        let mut chain = Vec::new();
        for file in files {
            if let Ok(bytes) = std::fs::read(format!(r"C:\Windows\Fonts\{file}")) {
                fonts.font_data.insert(file.into(), Arc::new(FontData::from_owned(bytes)));
                chain.push(file.to_owned());
                break;
            }
        }
        chain.extend(fallback.iter().cloned());
        fonts.families.insert(family, chain);
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        use egui::TextStyle::*;
        s.text_styles = [
            (Small, regular(12.0)),
            (Body, regular(14.0)),
            (Button, bold(14.0)),
            (Heading, bold(22.0)),
            (Monospace, FontId::monospace(13.0)),
        ]
        .into();
        s.spacing.item_spacing = egui::vec2(10.0, 6.0);
        s.spacing.button_padding = egui::vec2(12.0, 6.0);
        s.spacing.interact_size.y = 28.0;
        s.interaction.selectable_labels = false;
        let v = &mut s.visuals;
        v.panel_fill = PAGE;
        v.window_fill = RAISED;
        v.window_stroke = Stroke::new(1.0, AXIS);
        v.extreme_bg_color = PAGE;
        v.override_text_color = Some(INK);
        for w in [&mut v.widgets.noninteractive, &mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(8);
            w.bg_stroke = Stroke::NONE;
            w.expansion = 0.0;
        }
        v.widgets.inactive.weak_bg_fill = RAISED;
        v.widgets.inactive.bg_fill = RAISED;
        v.widgets.hovered.weak_bg_fill = GRID;
        v.widgets.active.weak_bg_fill = AXIS;
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, AXIS);
        v.slider_trailing_fill = true;
        paint_selection(s);
    });
}

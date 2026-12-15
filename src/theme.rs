use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, TextStyle,
};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

pub const BG_CANVAS: Color32 = Color32::from_rgb(0x1e, 0x1e, 0x1e);
pub const BG_SIDEBAR: Color32 = Color32::from_rgb(0x18, 0x18, 0x18);
pub const SURFACE: Color32 = Color32::from_rgb(0x26, 0x26, 0x26);
pub const HOVER: Color32 = Color32::from_rgb(0x2f, 0x2f, 0x2f);
pub const BORDER: Color32 = Color32::from_rgb(0x2e, 0x2e, 0x2e);
pub const BORDER_STRONG: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3a);
pub const TEXT: Color32 = Color32::from_rgb(0xdc, 0xdc, 0xdc);
pub const TEXT_MUTED: Color32 = Color32::from_rgb(0x9a, 0x9a, 0x9a);
pub const TEXT_FAINT: Color32 = Color32::from_rgb(0x6f, 0x6f, 0x6f);

pub const DEFAULT_ACCENT: [u8; 3] = [0xe5, 0x48, 0x4d];
pub const ACCENT_PRESETS: [(&str, [u8; 3]); 7] = [
    ("Red", [0xe5, 0x48, 0x4d]),
    ("Orange", [0xe5, 0x93, 0x3a]),
    ("Green", [0x46, 0xa7, 0x58]),
    ("Teal", [0x2f, 0xb3, 0xb3]),
    ("Blue", [0x5b, 0x8d, 0xef]),
    ("Purple", [0x8b, 0x6c, 0xef]),
    ("Pink", [0xd8, 0x6e, 0xc2]),
];

static ACCENT_PACKED: AtomicU32 = AtomicU32::new(0x00e5_484d);

pub fn set_accent_rgb(rgb: [u8; 3]) {
    let packed = ((rgb[0] as u32) << 16) | ((rgb[1] as u32) << 8) | rgb[2] as u32;
    ACCENT_PACKED.store(packed, Ordering::Relaxed);
}

pub fn accent_rgb() -> [u8; 3] {
    let v = ACCENT_PACKED.load(Ordering::Relaxed);
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

pub fn accent() -> Color32 {
    let rgb = accent_rgb();
    Color32::from_rgb(rgb[0], rgb[1], rgb[2])
}

/// Selection fill: current accent at ~19% alpha, premultiplied.
pub fn accent_soft() -> Color32 {
    let c = accent();
    let scale = |x: u8| ((x as u16 * 48 + 127) / 255) as u8;
    Color32::from_rgba_premultiplied(scale(c.r()), scale(c.g()), scale(c.b()), 48)
}

pub fn apply_accent_visuals(ctx: &egui::Context) {
    let bg = accent_soft();
    let stroke = Stroke::new(1.0, accent());
    ctx.all_styles_mut(|style| {
        style.visuals.selection.bg_fill = bg;
        style.visuals.selection.stroke = stroke;
    });
}
/// Canvas dot grid: white at ~5.5% alpha, premultiplied.
pub const GRID_DOT: Color32 = Color32::from_rgba_premultiplied(14, 14, 14, 14);
/// Subtle hover wash on transparent blocks.
pub const HOVER_FAINT: Color32 = Color32::from_rgba_premultiplied(8, 8, 8, 8);
pub const CODE_BG: Color32 = Color32::from_rgb(0x2a, 0x2a, 0x30);
pub const EDITOR_BG: Color32 = Color32::from_rgb(0x24, 0x24, 0x24);

pub fn regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("medium".into()))
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("semibold".into()))
}

pub fn mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

pub fn install(ctx: &egui::Context) {
    set_accent_rgb(DEFAULT_ACCENT);
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        "inter_regular".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Regular.otf"
        ))),
    );
    fonts.font_data.insert(
        "inter_medium".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Medium.otf"
        ))),
    );
    fonts.font_data.insert(
        "inter_semibold".to_owned(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-SemiBold.otf"
        ))),
    );
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, "inter_regular".to_owned());
    fonts.families.insert(
        FontFamily::Name("medium".into()),
        vec!["inter_medium".to_owned()],
    );
    fonts.families.insert(
        FontFamily::Name("semibold".into()),
        vec!["inter_semibold".to_owned()],
    );
    ctx.set_fonts(fonts);

    ctx.set_theme(egui::Theme::Dark);

    let mut v = egui::Visuals::dark();
    v.panel_fill = BG_SIDEBAR;
    v.window_fill = SURFACE;
    v.extreme_bg_color = Color32::from_rgb(0x14, 0x14, 0x14);
    v.faint_bg_color = HOVER;
    v.code_bg_color = CODE_BG;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = accent_soft();
    v.selection.stroke = Stroke::new(1.0, accent());

    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.noninteractive.corner_radius = CornerRadius::same(6);

    v.widgets.inactive.bg_fill = SURFACE;
    v.widgets.inactive.weak_bg_fill = SURFACE;
    v.widgets.inactive.bg_stroke = Stroke::new(1.0, BORDER);
    v.widgets.inactive.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.inactive.corner_radius = CornerRadius::same(6);

    v.widgets.hovered.bg_fill = HOVER;
    v.widgets.hovered.weak_bg_fill = HOVER;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.hovered.corner_radius = CornerRadius::same(6);

    v.widgets.active.bg_fill = Color32::from_rgb(0x3a, 0x3a, 0x3a);
    v.widgets.active.weak_bg_fill = Color32::from_rgb(0x3a, 0x3a, 0x3a);
    v.widgets.active.bg_stroke = Stroke::new(1.0, BORDER_STRONG);
    v.widgets.active.fg_stroke = Stroke::new(1.0, TEXT);
    v.widgets.active.corner_radius = CornerRadius::same(6);

    v.widgets.open = v.widgets.active;
    ctx.set_visuals(v);

    ctx.global_style_mut(|style| {
        style.spacing.item_spacing = egui::vec2(8.0, 8.0);
        style.spacing.button_padding = egui::vec2(8.0, 4.0);
        style.spacing.interact_size = egui::vec2(28.0, 24.0);
        style.text_styles.insert(TextStyle::Body, regular(14.0));
        style.text_styles.insert(TextStyle::Button, regular(13.5));
        style.text_styles.insert(TextStyle::Small, regular(11.5));
        style.text_styles.insert(TextStyle::Heading, semibold(20.0));
        style.text_styles.insert(TextStyle::Monospace, mono(13.0));
    });
}

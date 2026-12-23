//! Aspecto común del programa y del instalador.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Response, RichText,
    Sense, TextureHandle, TextureOptions, Ui, vec2,
};
use std::sync::Arc;

pub const PAGE: Color32 = Color32::from_rgb(0x07, 0x0D, 0x18);
pub const SURFACE: Color32 = Color32::from_rgb(0x0E, 0x18, 0x28);
pub const GRID: Color32 = Color32::from_rgb(0x1E, 0x2D, 0x44);
pub const INK: Color32 = Color32::from_rgb(0xED, 0xF4, 0xFC);
pub const MUTED: Color32 = Color32::from_rgb(0x93, 0xA4, 0xBC);
/// Acento de la interfaz; las gráficas usan sus propios colores.
pub const ACCENT: Color32 = Color32::from_rgb(0x16, 0x68, 0xC7);
pub const ACCENT_HOT: Color32 = Color32::from_rgb(0x2A, 0x8C, 0xF0);
pub const ICE: Color32 = Color32::from_rgb(0x7F, 0xE3, 0xFF);

static LOGO: &[u8] = include_bytes!("../assets/logo.png");
/// Dibujo simplificado para 48 px o menos.
static LOGO_SMALL: &[u8] = include_bytes!("../assets/logo-small.png");

pub fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(LOGO_SMALL).unwrap_or_default()
}

pub fn logo(ctx: &egui::Context, small: bool) -> TextureHandle {
    let png = if small { LOGO_SMALL } else { LOGO };
    let i = eframe::icon_data::from_png_bytes(png).unwrap_or_default();
    let img = egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba);
    let options = TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    ctx.load_texture("logo", img, options)
}

fn bold() -> FontFamily {
    FontFamily::Name("bold".into())
}

pub fn title(size: f32) -> FontId {
    FontId::new(size, bold())
}

pub fn heading(text: impl Into<String>, size: f32) -> RichText {
    RichText::new(text).font(title(size)).color(INK)
}

pub fn apply(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    fonts.families.insert(bold(), fallback);
    // Segoe UI viene con Windows; si faltara, queda la fuente por defecto.
    let dir = std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into());
    for (file, family) in [("segoeui.ttf", FontFamily::Proportional), ("seguisb.ttf", bold())] {
        if let Ok(data) = std::fs::read(format!(r"{dir}\Fonts\{file}")) {
            fonts.font_data.insert(file.into(), Arc::new(FontData::from_owned(data)));
            fonts.families.entry(family).or_default().insert(0, file.into());
        }
    }
    ctx.set_fonts(fonts);
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|s| {
        let v = &mut s.visuals;
        v.panel_fill = PAGE;
        v.window_fill = SURFACE;
        v.extreme_bg_color = GRID;
        v.override_text_color = Some(INK);
        v.selection.bg_fill = ACCENT;
        v.hyperlink_color = ICE;
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(7);
        }
        v.widgets.inactive.weak_bg_fill = GRID;
        v.widgets.inactive.bg_fill = GRID;
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, Color32::from_rgb(0x3A, 0x4C, 0x68));
        v.widgets.hovered.weak_bg_fill = Color32::from_rgb(0x2A, 0x3D, 0x5A);
        s.spacing.item_spacing = vec2(10.0, 8.0);
        s.spacing.button_padding = vec2(12.0, 5.0);
        s.spacing.interact_size.y = 26.0;
        for (style, size) in [(egui::TextStyle::Body, 14.0), (egui::TextStyle::Button, 14.0), (egui::TextStyle::Small, 11.5)] {
            s.text_styles.insert(style, FontId::proportional(size));
        }
    });
}

/// Botón principal, con una transición suave al pasar el ratón.
pub fn primary(ui: &mut Ui, text: &str, min_width: f32) -> Response {
    let galley = ui.painter().layout_no_wrap(text.into(), title(14.5), Color32::WHITE);
    let size = vec2((galley.size().x + 36.0).max(min_width), 38.0);
    let (rect, r) = ui.allocate_exact_size(size, Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), text));
    let hot = ui.ctx().animate_bool_with_time(r.id, r.hovered() || r.has_focus(), 0.15);
    let fill = ACCENT.lerp_to_gamma(ACCENT_HOT, hot * 0.5);
    let press = if r.is_pointer_button_down_on() { -1.0 } else { hot };
    ui.painter().rect_filled(rect.expand(press), 10.0, fill);
    if r.has_focus() {
        ui.painter().rect_stroke(rect.expand(3.0), 12.0, (1.5, ICE), egui::StrokeKind::Outside);
    }
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, Color32::WHITE);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Fila-tarjeta con interruptor animado; toda la tarjeta se puede pulsar.
pub fn toggle_card(ui: &mut Ui, on: &mut bool, name: &str, detail: &str) -> Response {
    let (rect, mut r) = ui.allocate_exact_size(vec2(ui.available_width(), 62.0), Sense::click());
    if r.clicked() {
        *on = !*on;
        r.mark_changed();
    }
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, ui.is_enabled(), *on, name));
    let hover = ui.ctx().animate_bool_with_time(r.id.with("hover"), r.hovered() || r.has_focus(), 0.15);
    let t = ui.ctx().animate_bool_with_time(r.id.with("on"), *on, 0.18);
    let p = ui.painter();
    p.rect_filled(rect, 10.0, SURFACE.lerp_to_gamma(GRID, hover * 0.7));
    let border = GRID.lerp_to_gamma(ACCENT, t * 0.8);
    p.rect_stroke(rect, 10.0, (1.0, border), egui::StrokeKind::Inside);
    let left = rect.left_center() + vec2(16.0, 0.0);
    p.text(left - vec2(0.0, 10.0), egui::Align2::LEFT_CENTER, name, title(14.5), INK);
    p.text(left + vec2(0.0, 11.0), egui::Align2::LEFT_CENTER, detail, FontId::proportional(12.5), MUTED);
    let track = egui::Rect::from_center_size(rect.right_center() - vec2(36.0, 0.0), vec2(40.0, 22.0));
    p.rect_filled(track, 11.0, Color32::from_rgb(0x3A, 0x4C, 0x68).lerp_to_gamma(ACCENT_HOT, t));
    let x = egui::lerp(track.left() + 11.0..=track.right() - 11.0, t);
    p.circle_filled(egui::pos2(x, track.center().y), 8.0, Color32::WHITE);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Medidor de tramos, como el cristal del logo. `lit` da el brillo (0 a 1) del
/// tramo `i` de `n`.
fn segments(ui: &mut Ui, height: f32, lit: impl Fn(f32, f32) -> f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let n = (rect.width() / 22.0).floor().max(1.0);
    let (tip, gap) = (height * 0.45, 4.0);
    let step = (rect.width() - tip) / n;
    for i in 0..n as usize {
        let (a, b) = (rect.left() + i as f32 * step, rect.left() + (i + 1) as f32 * step - gap);
        let t = lit(i as f32, n).clamp(0.0, 1.0);
        let on = ACCENT_HOT.lerp_to_gamma(ICE, i as f32 / n);
        for (y, shade) in [(rect.top(), 1.0), (rect.bottom(), 0.78)] {
            let c = rect.center().y;
            let points = vec![egui::pos2(a, y), egui::pos2(b, y), egui::pos2(b + tip, c), egui::pos2(a + tip, c)];
            let color = GRID.lerp_to_gamma(on.lerp_to_gamma(PAGE, 1.0 - shade), t);
            ui.painter().add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
        }
    }
}

pub fn progress(ui: &mut Ui, fraction: f32) {
    segments(ui, 10.0, |i, n| fraction * n - i);
}

/// Trabajo sin porcentaje conocido: una onda que recorre el medidor.
pub fn working(ui: &mut Ui, time: f64) {
    segments(ui, 14.0, |i, n| {
        let head = (time * 0.6).fract() as f32 * n;
        1.0 - (head - i).rem_euclid(n) / 9.0
    });
}

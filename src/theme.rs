//! Aspecto común del programa y del instalador.

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Response, RichText,
    Sense, TextureHandle, TextureOptions, Ui, vec2,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

// Modo oscuro. El instalador y el paisaje del editor usan siempre estos.
pub const PAGE: Color32 = Color32::from_rgb(0x07, 0x0D, 0x18);
pub const SURFACE: Color32 = Color32::from_rgb(0x0E, 0x18, 0x28);
pub const GRID: Color32 = Color32::from_rgb(0x1E, 0x2D, 0x44);
pub const INK: Color32 = Color32::from_rgb(0xED, 0xF4, 0xFC);
pub const MUTED: Color32 = Color32::from_rgb(0x93, 0xA4, 0xBC);
/// Acento de la interfaz; las gráficas usan sus propios colores.
pub const ACCENT: Color32 = Color32::from_rgb(0x16, 0x68, 0xC7);
pub const ACCENT_HOT: Color32 = Color32::from_rgb(0x2A, 0x8C, 0xF0);
pub const ICE: Color32 = Color32::from_rgb(0x7F, 0xE3, 0xFF);

struct Colors {
    page: Color32,
    surface: Color32,
    grid: Color32,
    ink: Color32,
    muted: Color32,
    ice: Color32,
    edge: Color32,
    hover: Color32,
    banner: Color32,
}

static DARK: Colors = Colors {
    page: PAGE,
    surface: SURFACE,
    grid: GRID,
    ink: INK,
    muted: MUTED,
    ice: ICE,
    edge: Color32::from_rgb(0x3A, 0x4C, 0x68),
    hover: Color32::from_rgb(0x2A, 0x3D, 0x5A),
    banner: Color32::from_rgb(0x0F, 0x27, 0x47),
};

static LIGHT: Colors = Colors {
    page: Color32::from_rgb(0xE6, 0xEE, 0xF6),
    surface: Color32::from_rgb(0xFC, 0xFD, 0xFF),
    grid: Color32::from_rgb(0xD6, 0xE1, 0xED),
    ink: Color32::from_rgb(0x0B, 0x1B, 0x30),
    muted: Color32::from_rgb(0x4E, 0x61, 0x7A),
    ice: Color32::from_rgb(0x0A, 0x6A, 0xA8),
    edge: Color32::from_rgb(0xA6, 0xB8, 0xCE),
    hover: Color32::from_rgb(0xC3, 0xD3, 0xE5),
    banner: Color32::from_rgb(0xD9, 0xE9, 0xFB),
};

static IS_LIGHT: AtomicBool = AtomicBool::new(false);

pub fn light() -> bool {
    IS_LIGHT.load(Ordering::Relaxed)
}

/// Después hay que llamar a `style` para que lo noten los controles.
pub fn set_light(on: bool) {
    IS_LIGHT.store(on, Ordering::Relaxed);
}

fn colors() -> &'static Colors {
    if light() { &LIGHT } else { &DARK }
}

pub fn page() -> Color32 {
    colors().page
}
pub fn surface() -> Color32 {
    colors().surface
}
pub fn grid() -> Color32 {
    colors().grid
}
pub fn ink() -> Color32 {
    colors().ink
}
pub fn muted() -> Color32 {
    colors().muted
}
pub fn ice() -> Color32 {
    colors().ice
}
pub fn banner() -> Color32 {
    colors().banner
}

/// Color de datos usado como texto: sobre fondo claro se oscurece para que se lea.
pub fn readable(c: Color32) -> Color32 {
    match light() {
        false => c,
        true if c.r().min(c.g()).min(c.b()) > 0xC0 => ink(),
        true => c.lerp_to_gamma(Color32::BLACK, 0.4),
    }
}

/// Geist con cifras de ancho fijo (ver `tools/geist-tabular.pl`).
static GEIST: &[u8] = include_bytes!("../assets/Geist-Regular.ttf");
pub static GEIST_SEMIBOLD: &[u8] = include_bytes!("../assets/Geist-SemiBold.ttf");
/// Nombre con el que Windows conoce a `GEIST_SEMIBOLD`.
pub const GEIST_SEMIBOLD_NAME: &str = "Geist Drimitor";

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
    RichText::new(text).font(title(size)).color(ink())
}

pub fn apply(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    fonts.families.insert(bold(), fallback);
    for (name, data, family) in [("geist", GEIST, FontFamily::Proportional), ("geist-semibold", GEIST_SEMIBOLD, bold())] {
        fonts.font_data.insert(name.into(), Arc::new(FontData::from_static(data)));
        fonts.families.entry(family).or_default().insert(0, name.into());
    }
    ctx.set_fonts(fonts);
    style(ctx);
}

/// Colores y medidas de los controles, según el modo.
pub fn style(ctx: &egui::Context) {
    let theme = if light() { egui::Theme::Light } else { egui::Theme::Dark };
    ctx.set_theme(theme);
    ctx.style_mut_of(theme, |s| {
        let v = &mut s.visuals;
        v.panel_fill = page();
        v.window_fill = surface();
        v.extreme_bg_color = grid();
        // Lo elegido va sobre azul: su texto es claro en los dos modos.
        v.selection.stroke.color = INK;
        v.widgets.noninteractive.fg_stroke.color = ink();
        v.selection.bg_fill = ACCENT;
        v.hyperlink_color = ice();
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(7);
            w.fg_stroke.color = ink();
        }
        v.widgets.inactive.weak_bg_fill = grid();
        v.widgets.inactive.bg_fill = grid();
        v.widgets.inactive.bg_stroke = egui::Stroke::new(1.0, colors().edge);
        v.widgets.hovered.weak_bg_fill = colors().hover;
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
        ui.painter().rect_stroke(rect.expand(3.0), 12.0, (1.5, ice()), egui::StrokeKind::Outside);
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
    p.rect_filled(rect, 10.0, surface().lerp_to_gamma(grid(), hover * 0.7));
    let border = grid().lerp_to_gamma(ACCENT, t * 0.8);
    p.rect_stroke(rect, 10.0, (1.0, border), egui::StrokeKind::Inside);
    let left = rect.left_center() + vec2(16.0, 0.0);
    p.text(left - vec2(0.0, 10.0), egui::Align2::LEFT_CENTER, name, title(14.5), ink());
    p.text(left + vec2(0.0, 11.0), egui::Align2::LEFT_CENTER, detail, FontId::proportional(12.5), muted());
    let track = egui::Rect::from_center_size(rect.right_center() - vec2(36.0, 0.0), vec2(40.0, 22.0));
    p.rect_filled(track, 11.0, colors().edge.lerp_to_gamma(ACCENT_HOT, t));
    let x = egui::lerp(track.left() + 11.0..=track.right() - 11.0, t);
    p.circle_filled(egui::pos2(x, track.center().y), 8.0, Color32::WHITE);
    r.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// Medidor de tramos, como el cristal del logo. `lit` da el brillo (0 a 1) del
/// tramo `i` de `n`.
fn segments(ui: &mut Ui, height: f32, from: Color32, to: Color32, lit: impl Fn(f32, f32) -> f32) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let n = (rect.width() / 22.0).floor().max(1.0);
    let (tip, gap) = (height * 0.45, 4.0);
    let step = (rect.width() - tip) / n;
    for i in 0..n as usize {
        let (a, b) = (rect.left() + i as f32 * step, rect.left() + (i + 1) as f32 * step - gap);
        let t = lit(i as f32, n).clamp(0.0, 1.0);
        let on = from.lerp_to_gamma(to, i as f32 / n);
        for (y, shade) in [(rect.top(), 1.0), (rect.bottom(), 0.78)] {
            let c = rect.center().y;
            let points = vec![egui::pos2(a, y), egui::pos2(b, y), egui::pos2(b + tip, c), egui::pos2(a + tip, c)];
            let color = grid().lerp_to_gamma(on.lerp_to_gamma(page(), 1.0 - shade), t);
            ui.painter().add(egui::Shape::convex_polygon(points, color, egui::Stroke::NONE));
        }
    }
}

/// Si Windows tiene activados los efectos de animación.
pub fn motion() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SystemParametersInfoW};
    let mut on = 1i32;
    unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, (&raw mut on).cast(), 0) };
    on != 0
}

/// Texto a medio descifrar: `t` va de 0 a 1 y las letras se fijan de izquierda a derecha.
/// Las cifras se cambian por cifras y los signos no se tocan, para que el ancho casi no varíe.
pub fn decode(text: &str, t: f32) -> String {
    if t >= 1.0 {
        return text.into();
    }
    let t = t.max(0.0);
    let n = text.chars().count() as f32;
    let step = (t * 16.0) as u32;
    text.chars().enumerate().map(|(i, c)| {
        let set: &[u8] = match c {
            _ if (i as f32 + 1.0) / (n + 1.0) <= t => return c,
            '0'..='9' => b"0123456789",
            c if c.is_uppercase() => b"ABCDEFHKLNPRSTUVXYZ",
            c if c.is_alphabetic() => b"abcdeghknopqsuvxyz",
            _ => return c,
        };
        let mix = (i as u32 * 31 + step * 17 + 7).wrapping_mul(2_654_435_761) >> 16;
        set[mix as usize % set.len()] as char
    }).collect()
}

/// Uso de una pieza, con los mismos tramos y en su color.
pub fn meter(ui: &mut Ui, fraction: f32, color: Color32) {
    segments(ui, 10.0, color, color, |i, n| fraction * n - i);
}

pub fn progress(ui: &mut Ui, fraction: f32) {
    segments(ui, 10.0, ACCENT_HOT, ice(), |i, n| fraction * n - i);
}

/// Trabajo sin porcentaje conocido: una onda que recorre el medidor.
pub fn working(ui: &mut Ui, time: f64) {
    segments(ui, 14.0, ACCENT_HOT, ice(), |i, n| {
        let head = (time * 0.6).fract() as f32 * n;
        1.0 - (head - i).rem_euclid(n) / 9.0
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decoding_ends_in_the_text() {
        let text = "Año 2026 · 45 °C";
        assert_eq!(decode(text, 1.0), text);
        assert_eq!(decode(text, f32::INFINITY), text);
        let start = decode(text, -1.0);
        assert_ne!(start, text);
        // Los signos y espacios quedan en su sitio desde el principio.
        assert!(start.contains(" · ") && start.contains(" °"));
        assert!(decode(text, 0.6).starts_with("Año 2026"));
    }

    #[test]
    fn las_cifras_miden_lo_mismo() {
        let ctx = egui::Context::default();
        apply(&ctx);
        ctx.run_ui(Default::default(), |ui| {
            for font in [FontId::proportional(14.0), title(14.0)] {
                let width = |t: &str| ui.painter().layout_no_wrap(t.into(), font.clone(), ink()).size().x;
                for d in 0..10 {
                    assert_eq!(width(&format!("{d}{d}{d}")), width("000"), "{font:?} {d}");
                }
            }
        }).textures_delta.clear();
    }
}

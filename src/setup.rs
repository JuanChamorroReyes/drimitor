//! Ventana del instalador, del actualizador y del desinstalador.

use crate::install::{self, Job, Options, Outcome};
use crate::theme::{self, ACCENT, ACCENT_HOT, ICE, GRID, INK, MUTED, PAGE, heading};
use crate::update::CURRENT;
use eframe::egui::{
    self, Align2, Color32, FontId, Key, Pos2, Rect, RichText, Sense, Stroke, TextureHandle, Ui,
    UiBuilder, ViewportCommand, pos2, vec2,
};
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

pub const UPDATE_TITLE: &str = "Actualizando Drimitor";
const SIZE: egui::Vec2 = vec2(860.0, 540.0);
const SIDE: f32 = 330.0;

#[derive(Clone, Copy, PartialEq)]
pub enum Mode {
    Install,
    Update,
    Uninstall,
}

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Welcome,
    Options,
    Goodbye,
    Working,
    Finished(Outcome),
}

pub fn run(mode: Mode) -> eframe::Result {
    let title = match mode {
        Mode::Install => "Instalar Drimitor",
        Mode::Update => UPDATE_TITLE,
        Mode::Uninstall => "Desinstalar Drimitor",
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(SIZE)
            .with_resizable(false)
            .with_decorations(false)
            .with_icon(theme::icon()),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(title, options, Box::new(move |cc| Ok(Box::new(Setup::new(cc, mode, title)))))
}

struct Setup {
    mode: Mode,
    page: Page,
    since: f64,
    logo: TextureHandle,
    options: Options,
    had_driver: bool,
    installed: Option<String>,
    delete_settings: bool,
    job: Option<Receiver<Outcome>>,
    rounded: bool,
    title: &'static str,
}

impl Setup {
    fn new(cc: &eframe::CreationContext<'_>, mode: Mode, title: &'static str) -> Self {
        theme::apply(&cc.egui_ctx);
        let mut s = Self {
            mode,
            page: match mode {
                Mode::Uninstall => Page::Goodbye,
                _ => Page::Welcome,
            },
            since: 0.0,
            logo: theme::logo(&cc.egui_ctx, false),
            options: install::current_options(),
            had_driver: install::has_driver(),
            installed: install::installed_version(),
            delete_settings: false,
            job: None,
            rounded: false,
            title,
        };
        if mode == Mode::Update {
            s.start(&cc.egui_ctx, 0.0);
        }
        s
    }

    fn go(&mut self, page: Page, now: f64) {
        self.page = page;
        self.since = now;
    }

    fn start(&mut self, ctx: &egui::Context, now: f64) {
        let job = match self.mode {
            Mode::Install => Job::Install(self.options),
            Mode::Update => Job::Update,
            Mode::Uninstall => Job::Uninstall,
        };
        let (tx, rx) = channel();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(install::run_elevated(job));
            ctx.request_repaint();
        });
        self.job = Some(rx);
        self.go(Page::Working, now);
    }

    fn open_app(&self, ctx: &egui::Context) {
        let _ = std::process::Command::new(install::exe()).spawn();
        ctx.send_viewport_cmd(ViewportCommand::Close);
    }
}

fn ease(t: f64) -> f32 {
    let t = t.clamp(0.0, 1.0) as f32;
    1.0 - (1.0 - t).powi(3)
}

impl eframe::App for Setup {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let now = ui.input(|i| i.time);
        if !self.rounded {
            self.rounded = crate::round_corners(self.title);
        }
        // Mínimo 1,2 s para que la animación no sea un parpadeo.
        if self.page == Page::Working
            && now - self.since > 1.2
            && let Some(outcome) = self.job.as_ref().and_then(|j| j.try_recv().ok())
        {
            let ok = matches!(outcome, Outcome::Done | Outcome::DoneWithoutDriver);
            if ok && self.mode == Mode::Uninstall && self.delete_settings {
                install::delete_settings();
            }
            if ok && self.mode == Mode::Update {
                self.open_app(&ctx);
            }
            self.go(Page::Finished(outcome), now);
        }

        let full = ui.max_rect();
        ui.painter().rect_filled(full, 0.0, PAGE);
        let side = Rect::from_min_size(full.min, vec2(SIDE, full.height()));
        // Solo zonas sin botones: al arrastrar, Windows se queda con el clic.
        let bar = Rect::from_min_max(side.right_top(), pos2(full.right() - 50.0, full.top() + 48.0));
        for (i, zone) in [side, bar].into_iter().enumerate() {
            if ui.interact(zone, egui::Id::unique(("drag", i)), Sense::drag()).drag_started() {
                ctx.send_viewport_cmd(ViewportCommand::StartDrag);
            }
        }
        self.side(ui, side, now);

        let t = ease((now - self.since) / 0.45);
        let mut area = Rect::from_min_max(pos2(side.right() + 44.0, full.top() + 56.0), full.max - vec2(44.0, 34.0));
        area = area.translate(vec2(36.0 * (1.0 - t), 0.0));
        ui.scope_builder(UiBuilder::new().max_rect(area), |ui| {
            ui.multiply_opacity(t);
            self.content(ui, now);
        });
        if self.page != Page::Working {
            self.close_button(ui, full);
        }
        // Los copos se mueven a unos 60 fps.
        ctx.request_repaint_after(Duration::from_millis(16));
    }
}

impl Setup {
    fn close_button(&self, ui: &mut Ui, full: Rect) {
        let r = Rect::from_center_size(full.right_top() + vec2(-26.0, 26.0), vec2(32.0, 32.0));
        let resp = ui.interact(r, egui::Id::unique("close"), Sense::click()).on_hover_text("Cerrar");
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Cerrar"));
        let color = MUTED.lerp_to_gamma(INK, ui.ctx().animate_bool(resp.id, resp.hovered()));
        if resp.hovered() {
            ui.painter().rect_filled(r, 8.0, GRID);
        }
        let (c, d) = (r.center(), 5.0);
        for s in [-1.0, 1.0] {
            ui.painter().line_segment([c + vec2(-d, -d * s), c + vec2(d, d * s)], Stroke::new(1.6, color));
        }
        if resp.clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
        }
    }

    /// Panel lateral: degradado, copos de hielo y logo que respira.
    fn side(&self, ui: &mut Ui, rect: Rect, now: f64) {
        let p = ui.painter().with_clip_rect(rect);
        let (top, bottom) = (Color32::from_rgb(0x0A, 0x1A, 0x33), Color32::from_rgb(0x0F, 0x4C, 0x8F));
        let mut mesh = egui::Mesh::default();
        for (pos, color) in [
            (rect.left_top(), top),
            (rect.right_top(), PAGE.lerp_to_gamma(top, 0.6)),
            (rect.right_bottom(), top.lerp_to_gamma(bottom, 0.7)),
            (rect.left_bottom(), bottom),
        ] {
            mesh.colored_vertex(pos, color);
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        p.add(mesh);

        let busy = self.page == Page::Working;
        let speed = if busy { 2.4 } else { 1.0 };
        for i in 0..46u32 {
            // Valores fijos por copo, a partir de su índice.
            let h = |k: u32| {
                let mut x = (i * 8 + k + 1).wrapping_mul(0x9E37_79B9);
                x = (x ^ (x >> 15)).wrapping_mul(0x85EB_CA6B);
                x = (x ^ (x >> 13)).wrapping_mul(0xC2B2_AE35);
                ((x ^ (x >> 16)) & 0xFFFF) as f32 / 65536.0
            };
            let life = ((now as f32 * (0.05 + 0.07 * h(1)) * speed) + h(2)).fract();
            let sway = (now as f32 * (0.6 + h(3)) + h(4) * 6.3).sin() * 14.0;
            let pos = pos2(rect.left() + h(5) * rect.width() + sway, rect.top() - 10.0 + life * rect.height());
            let fade = (1.0 - life) * (life * 8.0).min(1.0);
            let color = ACCENT_HOT.lerp_to_gamma(ICE, h(6));
            p.circle_filled(pos, 3.5 + 3.0 * h(7), color.gamma_multiply(fade * 0.12));
            p.circle_filled(pos, 0.8 + 1.6 * h(7), color.gamma_multiply(fade * 0.9));
        }

        let breath = (now * if busy { 3.2 } else { 1.4 }).sin() as f32;
        let c = pos2(rect.center().x, rect.top() + 200.0);
        for k in 0..10 {
            let a = 0.035 * (1.0 + 0.4 * breath);
            p.circle_filled(c, 80.0 + k as f32 * 9.0, ACCENT_HOT.gamma_multiply(a * (1.0 - k as f32 / 10.0)));
        }
        let logo = Rect::from_center_size(c, egui::Vec2::splat(156.0 + 2.5 * breath));
        p.image(self.logo.id(), logo, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
        if busy {
            // Anillo de luz mientras trabaja.
            for i in 0..56 {
                let a = now as f32 * 3.6 - i as f32 * 0.075;
                let k = 1.0 - i as f32 / 56.0;
                let color = ACCENT.lerp_to_gamma(ICE, k).gamma_multiply(k);
                p.circle_filled(c + 112.0 * vec2(a.cos(), a.sin()), 1.0 + 3.0 * k, color);
            }
        }
        p.text(pos2(c.x, rect.top() + 356.0), Align2::CENTER_CENTER, "Drimitor", theme::title(32.0), INK);
        p.text(pos2(c.x, rect.top() + 388.0), Align2::CENTER_CENTER, "El monitor de tu PC", FontId::proportional(14.0), Color32::from_rgb(0xBF, 0xD8, 0xF2));
        p.text(pos2(c.x, rect.bottom() - 24.0), Align2::CENTER_CENTER, format!("Versión {CURRENT}"), FontId::proportional(12.0), Color32::from_rgb(0xA9, 0xC6, 0xE6));
    }

    fn content(&mut self, ui: &mut Ui, now: f64) {
        ui.spacing_mut().item_spacing.y = 10.0;
        let enter = ui.input(|i| i.key_pressed(Key::Enter)) && ui.memory(|m| m.focused().is_none());
        match self.page {
            Page::Welcome => {
                ui.label(heading("Te damos la bienvenida", 27.0));
                text(ui, "Mira cómo está tu PC de un vistazo.");
                ui.add_space(14.0);
                for (name, detail) in [
                    ("Temperaturas y consumo", "De la CPU, la tarjeta gráfica y la memoria."),
                    ("Datos sobre tus juegos", "FPS y temperaturas en pantalla, solo si lo activas."),
                    ("Actualizaciones fáciles", "Te avisa cuando hay una versión nueva. Tú decides."),
                ] {
                    feature(ui, name, detail);
                }
                self.footer(ui, 0, |s, ui| {
                    if theme::primary(ui, "Continuar", 130.0).clicked() || enter {
                        s.go(Page::Options, now);
                    }
                });
            }
            Page::Options => {
                let again = self.installed.is_some();
                ui.label(heading(if again { "Drimitor ya está instalado" } else { "Elige tus opciones" }, 27.0));
                match &self.installed {
                    Some(v) if v != CURRENT => text(ui, &format!("Se cambiará la versión {v} por la {CURRENT}.")),
                    Some(_) => text(ui, "Puedes reinstalarlo o cambiar estas opciones."),
                    None => text(ui, "Puedes dejarlas como están y pulsar Instalar."),
                }
                ui.add_space(8.0);
                theme::toggle_card(ui, &mut self.options.desktop, "Acceso directo en el escritorio", "Para abrirlo rápidamente.");
                theme::toggle_card(ui, &mut self.options.autostart, "Iniciar con Windows", "Se abre en segundo plano, junto al reloj.");
                if self.had_driver {
                    text(ui, "El driver de temperaturas (PawnIO) ya está instalado.");
                } else {
                    theme::toggle_card(ui, &mut self.options.driver, "Driver de temperaturas (PawnIO)", "Permite ver la temperatura de la CPU y la RAM.");
                }
                self.footer(ui, 1, |s, ui| {
                    let label = if again { "Reinstalar" } else { "Instalar" };
                    if theme::primary(ui, label, 130.0).clicked() || enter {
                        s.start(ui.ctx(), now);
                    }
                    if ui.button("Atrás").clicked() {
                        s.go(Page::Welcome, now);
                    }
                });
            }
            Page::Goodbye => {
                ui.label(heading("¿Desinstalar Drimitor?", 27.0));
                text(ui, "Se quitarán el programa, sus accesos directos y el inicio con Windows.");
                ui.add_space(8.0);
                theme::toggle_card(ui, &mut self.delete_settings, "Borrar también mis ajustes", "Si no lo marcas, se conservarán por si vuelves.");
                text(ui, "El driver PawnIO se conserva, porque otros programas pueden usarlo. Puedes quitarlo desde Configuración > Aplicaciones.");
                self.footer(ui, 0, |s, ui| {
                    if theme::primary(ui, "Desinstalar", 130.0).clicked() {
                        s.start(ui.ctx(), now);
                    }
                    if ui.button("Cancelar").clicked() {
                        ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                    }
                });
            }
            Page::Working => {
                ui.add_space(110.0);
                ui.label(heading(match self.mode {
                    Mode::Install => "Instalando Drimitor…",
                    Mode::Update => "Actualizando Drimitor…",
                    Mode::Uninstall => "Desinstalando Drimitor…",
                }, 27.0));
                ui.add_space(6.0);
                theme::working(ui, now - self.since);
                ui.add_space(6.0);
                text(ui, if now - self.since < 4.0 {
                    "Si Windows te pide permiso, elige «Sí» para continuar."
                } else {
                    "Puede tardar un poco. No cierres esta ventana."
                });
            }
            Page::Finished(outcome) => self.finished(ui, outcome, now, enter),
        }
    }

    fn finished(&mut self, ui: &mut Ui, outcome: Outcome, now: f64, enter: bool) {
        let ok = matches!(outcome, Outcome::Done | Outcome::DoneWithoutDriver);
        let removing = self.mode == Mode::Uninstall;
        ui.add_space(96.0);
        let (title, body) = match (outcome, removing) {
            (Outcome::Done, true) => ("Listo, desinstalado", "Gracias por haber usado Drimitor."),
            (Outcome::Done, false) => ("¡Todo listo!", "Drimitor se instaló correctamente. Ya puedes abrirlo."),
            (Outcome::DoneWithoutDriver, _) => ("Instalado, con un detalle", "Drimitor funciona, pero faltó el driver de temperaturas. Revisa tu conexión a internet y vuelve a abrir el instalador."),
            (Outcome::Cancelled, _) => ("Falta tu permiso", "No se cambió nada. Pulsa Reintentar y elige «Sí» en el aviso de Windows."),
            (Outcome::Busy, _) => ("Drimitor sigue abierto", "Ciérralo y pulsa Reintentar."),
            (Outcome::Failed, _) => ("No se pudo completar", "Pulsa Reintentar. Si vuelve a fallar, reinicia el PC y prueba otra vez."),
        };
        ui.label(heading(title, 30.0));
        text(ui, body);
        self.footer(ui, 2, |s, ui| {
            let close = |ui: &Ui| ui.ctx().send_viewport_cmd(ViewportCommand::Close);
            if !ok {
                if theme::primary(ui, "Reintentar", 130.0).clicked() || enter {
                    s.start(ui.ctx(), now);
                }
            } else if removing {
                if theme::primary(ui, "Cerrar", 130.0).clicked() || enter {
                    close(ui);
                }
                return;
            } else if theme::primary(ui, "Abrir Drimitor", 150.0).clicked() || enter {
                s.open_app(ui.ctx());
            }
            if ui.button("Cerrar").clicked() {
                close(ui);
            }
        });
    }

    /// Botones abajo a la derecha y, al instalar, los pasos a la izquierda.
    fn footer(&mut self, ui: &mut Ui, step: usize, add: impl FnOnce(&mut Self, &mut Ui)) {
        let area = ui.max_rect();
        let row = Rect::from_min_max(pos2(area.left(), area.bottom() - 42.0), area.max);
        if self.mode == Mode::Install {
            for i in 0..3 {
                let t = ui.ctx().animate_bool_with_time(egui::Id::unique(("step", i)), i == step, 0.3);
                let x = row.left() + i as f32 * 16.0 + if i > step { 14.0 } else { 0.0 };
                let dot = Rect::from_min_size(pos2(x, row.center().y - 3.5), vec2(7.0 + 14.0 * t, 7.0));
                ui.painter().rect_filled(dot, 3.5, GRID.lerp_to_gamma(ACCENT_HOT, t));
            }
        }
        ui.scope_builder(
            UiBuilder::new().max_rect(row).layout(egui::Layout::right_to_left(egui::Align::Center)),
            |ui| add(self, ui),
        );
    }
}

fn text(ui: &mut Ui, s: &str) {
    ui.label(RichText::new(s).size(14.5).color(MUTED));
}

fn feature(ui: &mut Ui, name: &str, detail: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
    let p = ui.painter();
    let c = rect.left_center() + vec2(9.0, 0.0);
    // Cristal de dos caras, como el del logo.
    for (side, color) in [(-7.0, ICE), (7.0, ACCENT_HOT)] {
        let points = vec![c + vec2(0.0, -13.0), c + vec2(side, -7.0), c + vec2(side, 7.0), c + vec2(0.0, 13.0)];
        p.add(egui::Shape::convex_polygon(points, color, Stroke::NONE));
    }
    p.text(rect.left_center() + vec2(32.0, -10.0), Align2::LEFT_CENTER, name, theme::title(15.0), INK);
    p.text(rect.left_center() + vec2(32.0, 11.0), Align2::LEFT_CENTER, detail, FontId::proportional(13.0), MUTED);
}

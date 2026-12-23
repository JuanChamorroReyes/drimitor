//! Ventana principal.

use crate::config::{Config, Corner};
use crate::pawnio::Status;
use crate::sensors::{HISTORY, Info, Sample};
use crate::theme::{self, ACCENT, ICE, GRID, MUTED, SURFACE, heading};
use crate::update::{self, Phase};
use crate::{Shared, level};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, ViewportCommand, vec2};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

const fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}
const CPU: Color32 = rgb(crate::CPU_COLOR);
const GPU: Color32 = rgb(crate::GPU_COLOR);
const RAM: Color32 = rgb(crate::RAM_COLOR);

/// Alto de la barra superior.
const BAR: f32 = 48.0;

const INSTALL_CMD: &str = "winget install namazso.PawnIO";

#[derive(PartialEq)]
enum Tab {
    Panel,
    Sensors,
    Overlay,
}

pub struct App {
    shared: Arc<Shared>,
    tab: Tab,
    admin: bool,
    logo: egui::TextureHandle,
    minimize: bool,
    rounded: bool,
    /// Versión que el usuario prefirió dejar para luego.
    later: Option<String>,
    banner: Option<Phase>,
}

type History = Vec<(Instant, Sample)>;
type Series = (&'static str, Color32, fn(&Sample) -> Option<f64>);

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, shared: Arc<Shared>, minimize: bool) -> Self {
        theme::apply(&cc.egui_ctx);
        let _ = shared.ctx.set(cc.egui_ctx.clone());
        Self {
            tab: Tab::Panel,
            admin: crate::is_admin(),
            logo: theme::logo(&cc.egui_ctx, true),
            minimize,
            rounded: false,
            later: None,
            banner: None,
            shared,
        }

    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let before = self.shared.config.lock().unwrap().clone();
        let mut cfg = before.clone();

        if std::mem::take(&mut self.minimize) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
        }
        if !self.rounded {
            self.rounded = crate::round_corners(crate::TITLE);
        }
        let full = ui.max_rect();
        let (bar, body) = full.split_top_bottom_at_y(full.top() + BAR);
        ui.painter().rect_filled(full, 0.0, theme::PAGE);
        self.title_bar(ui, bar, &mut cfg);
        ui.scope_builder(egui::UiBuilder::new().max_rect(body.shrink2(vec2(12.0, 10.0))), |ui| {
            self.update_banner(ui);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tab {
                Tab::Panel => self.panel(ui),
                Tab::Sensors => self.sensors(ui),
                Tab::Overlay => self.settings(ui, &mut cfg),
            });
        });
        resize_edges(ui, full);

        if cfg != before {
            *self.shared.config.lock().unwrap() = cfg.clone();
            // Al arrastrar un control se guarda solo al soltarlo.
            if !ui.input(|i| i.pointer.any_down()) {
                cfg.save();
            }
        } else if ui.input(|i| i.pointer.any_released()) {
            cfg.save();
        }
    }
}

impl App {
    /// Barra propia en lugar de la de Windows: logo, pestañas y botones de ventana.
    fn title_bar(&mut self, ui: &mut Ui, bar: Rect, cfg: &mut Config) {
        ui.painter().rect_filled(bar, 0.0, SURFACE);
        ui.painter().hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, GRID));
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        // Va antes que los botones para quedar por debajo de ellos.
        let drag = ui.interact(bar, egui::Id::unique("bar"), Sense::click_and_drag());
        if drag.double_clicked() {
            ui.ctx().send_viewport_cmd(ViewportCommand::Maximized(!maximized));
        } else if drag.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }

        let mut right = bar.right();
        for (id, (button, name)) in [
            (WindowButton::Close, "Cerrar"),
            (WindowButton::Maximize(maximized), if maximized { "Restaurar" } else { "Maximizar" }),
            (WindowButton::Minimize, "Minimizar"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_min_max(Pos2::new(right - 46.0, bar.top()), Pos2::new(right, bar.bottom()));
            right = r.left();
            window_button(ui, id, r, button, name);
        }

        let content = Rect::from_min_max(bar.min + vec2(12.0, 0.0), Pos2::new(right - 10.0, bar.bottom()));
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        ui.scope_builder(egui::UiBuilder::new().max_rect(content).layout(layout), |ui| {
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(32.0, 32.0)));
            ui.add(egui::Label::new(heading("Drimitor", 18.0)).selectable(false));
            ui.add_space(12.0);
            ui.selectable_value(&mut self.tab, Tab::Panel, "Panel");
            ui.selectable_value(&mut self.tab, Tab::Sensors, "Sensores");
            ui.selectable_value(&mut self.tab, Tab::Overlay, "Overlay y ajustes");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Acoplada a un lado, la ventana puede quedar muy angosta; sigue en su pestaña.
                if ui.available_width() > 90.0 {
                    ui.checkbox(&mut cfg.overlay_enabled, "Overlay").on_hover_text("Ctrl+Shift+F10");
                }
            });
        });
    }

    /// Aviso de versión nueva, que se despliega y se recoge con suavidad.
    fn update_banner(&mut self, ui: &mut Ui) {
        let phase = self.shared.update.lock().unwrap().clone();
        let show = match &phase {
            Phase::Available(r) | Phase::Failed(r, _) => self.later.as_deref() != Some(&r.version),
            Phase::Downloading(..) | Phase::Installing => true,
            _ => false,
        };
        if show {
            self.banner = Some(phase);
        }
        let t = ui.ctx().animate_bool_with_time(egui::Id::unique("banner"), show, 0.3);
        if t == 0.0 {
            self.banner = None;
        }
        let Some(phase) = self.banner.clone() else { return };
        let full = ui.available_rect_before_wrap();
        const HEIGHT: f32 = 78.0;
        let (rect, _) = ui.allocate_exact_size(vec2(full.width(), HEIGHT * t), Sense::hover());
        let inner = Rect::from_min_size(rect.min - vec2(0.0, HEIGHT * (1.0 - t)), vec2(rect.width(), HEIGHT));
        ui.scope_builder(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            ui.multiply_opacity(t);
            ui.painter().rect_filled(inner, 10.0, Color32::from_rgb(0x0F, 0x27, 0x47));
            ui.painter().rect_stroke(inner, 10.0, (1.0, ACCENT), egui::StrokeKind::Inside);
            let body = inner.shrink2(vec2(18.0, 10.0));
            ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| match &phase {
                Phase::Available(_) | Phase::Failed(..) => {
                    let (r, error) = match &phase {
                        Phase::Failed(r, e) => (r.clone(), Some(e.clone())),
                        Phase::Available(r) => (r.clone(), None),
                        _ => return,
                    };
                    let action = if error.is_some() { "Reintentar" } else { "Actualizar" };
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if theme::primary(ui, action, 120.0).clicked() {
                            update::install(&self.shared, r.clone());
                        }
                        if ui.button("Más tarde").clicked() {
                            self.later = Some(r.version.clone());
                        }
                        ui.with_layout(egui::Layout::top_down(egui::Align::Min), |ui| {
                            ui.add_space(6.0);
                            if let Some(e) = error {
                                ui.label(heading("No se pudo actualizar", 16.0));
                                ui.add(egui::Label::new(RichText::new(e).color(MUTED)).truncate());
                                return;
                            }
                            ui.label(heading(format!("Hay una versión nueva: Drimitor {}", r.version), 16.0));
                            let first = r.notes.lines().filter(|l| !l.starts_with('#')).map(|l| l.trim_start_matches(['-', '*', ' ']))
                                .find(|l| !l.is_empty()).unwrap_or("Incluye mejoras y correcciones.");
                            let l = ui.add(egui::Label::new(RichText::new(first).color(MUTED)).truncate());
                            if r.notes.lines().count() > 1 {
                                l.on_hover_text(&r.notes);
                            }
                        });
                    });
                }
                Phase::Downloading(r, p) => {
                    ui.add_space(6.0);
                    ui.label(heading(format!("Descargando Drimitor {}… {:.0} %", r.version, *p * 100.0), 15.0));
                    ui.add_space(4.0);
                    theme::progress(ui, *p);
                }
                _ => {
                    ui.add_space(6.0);
                    ui.label(heading("Preparando la actualización…", 15.0));
                    ui.label(RichText::new("Drimitor se cerrará y volverá a abrirse solo.").color(MUTED));
                }
            });
        });
    }

    fn update_settings(&mut self, ui: &mut Ui, cfg: &mut Config) {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(heading("Actualizaciones", 15.0));
            ui.checkbox(&mut cfg.check_updates, "Avisarme cuando haya una versión nueva");
            ui.horizontal(|ui| {
                let phase = self.shared.update.lock().unwrap().clone();
                let busy = matches!(phase, Phase::Checking | Phase::Downloading(..) | Phase::Installing);
                if ui.add_enabled(!busy, egui::Button::new("Buscar ahora")).clicked() {
                    self.later = None;
                    update::check(&self.shared, true);
                }
                let status = match phase {
                    Phase::Checking => "Buscando…".to_string(),
                    Phase::UpToDate => "Tienes la última versión.".into(),
                    Phase::Available(r) => format!("Disponible la versión {}.", r.version),
                    Phase::Error(e) | Phase::Failed(_, e) => e,
                    _ => String::new(),
                };
                ui.label(RichText::new(status).color(ICE));
            });
            ui.label(RichText::new(format!("Versión instalada: {}", update::CURRENT)).color(MUTED));
        });
    }

    fn panel(&self, ui: &mut Ui) {
        let (now, history, info, status) = {
            let st = self.shared.state.lock().unwrap();
            let h: History = st.history.iter().cloned().collect();
            (st.now.clone(), h, st.info.clone(), st.temp_status.clone())
        };
        if history.is_empty() {
            ui.label(RichText::new("Leyendo sensores…").color(MUTED));
            return;
        }
        self.temp_notice(ui, &status);
        cards(ui, &now, &info);

        ui.columns(2, |c| {
            chart(&mut c[0], "Temperatura", "°C", 100.0, &history, &[
                ("CPU", CPU, |s| s.cpu_temp),
                ("GPU", GPU, |s| s.gpu.temp),
                ("RAM", RAM, |s| s.ram_temp()),
            ]);
            chart(&mut c[1], "Consumo", "W", 100.0, &history, &[
                ("CPU", CPU, |s| s.cpu_power),
                ("GPU", GPU, |s| s.gpu.power),
            ]);
        });
        chart(ui, "Uso", "%", 100.0, &history, &[
            ("CPU", CPU, |s| s.cpu_usage),
            ("GPU", GPU, |s| s.gpu.usage),
            ("RAM", RAM, |s| Some(s.ram_pct())),
        ]);
        cores(ui, &now);
    }

    /// Explica qué falta para leer la temperatura de la CPU.
    fn temp_notice(&self, ui: &mut Ui, status: &Status) {
        if *status == Status::Ok {
            return;
        }
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                match status {
                    Status::NotInstalled => {
                        ui.label(
                            "Falta la temperatura de la CPU y la RAM: Windows no las expone sin un driver. \
                             Instala PawnIO (firmado y gratuito) desde una terminal:",
                        );
                        ui.code(INSTALL_CMD);
                        if ui.button("Copiar").clicked() {
                            ui.ctx().copy_text(INSTALL_CMD.into());
                        }
                    }
                    Status::NeedsAdmin if !self.admin => {
                        ui.label("Las temperaturas de CPU y RAM y los FPS requieren permisos de administrador.");
                        if ui.button("Reiniciar como administrador").clicked()
                            && crate::relaunch_as_admin()
                        {
                            ui.ctx().send_viewport_cmd(ViewportCommand::Close);
                        }
                    }
                    Status::Error(e) => {
                        ui.label(format!(
                            "PawnIO respondió con el error {e}. La lectura solo es compatible con CPU Intel."
                        ));
                    }
                    _ => {
                        ui.label("PawnIO denegó el acceso a la temperatura de la CPU.");
                    }
                }
            });
        });
    }

    fn sensors(&self, ui: &mut Ui) {
        let (rows, extremes) = {
            let st = self.shared.state.lock().unwrap();
            (st.now.rows(), st.extremes.clone())
        };
        ui.horizontal(|ui| {
            ui.label(RichText::new("Mínimos y máximos desde que se abrió el programa").color(MUTED));
            if ui.button("Reiniciar").clicked() {
                self.shared.state.lock().unwrap().extremes.clear();
            }
        });
        let fmt = |v: Option<f64>, unit: &str| match v {
            Some(v) if matches!(unit, "MHz" | "%" | "°C" | "FPS") => format!("{v:.0} {unit}"),
            Some(v) => format!("{v:.1} {unit}"),
            None => "n/d".into(),
        };
        card(ui, |ui| {
            egui::Grid::new("sensors").num_columns(5).spacing([36.0, 6.0]).striped(true).show(ui, |ui| {
                for h in ["", "Sensor", "Actual", "Mínimo", "Máximo"] {
                    ui.label(RichText::new(h).color(MUTED));
                }
                ui.end_row();
                let mut last = "";
                for (i, (group, name, value, unit)) in rows.into_iter().enumerate() {
                    ui.strong(if group == last { "" } else { group });
                    last = group;
                    let e = extremes.get(i).copied().flatten();
                    ui.label(name);
                    ui.label(fmt(value, unit));
                    ui.label(fmt(e.map(|e| e.0), unit));
                    ui.label(fmt(e.map(|e| e.1), unit));
                    ui.end_row();
                }
            });
        });
    }

    fn settings(&mut self, ui: &mut Ui, cfg: &mut Config) {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(heading("Overlay para juegos", 14.5));
            ui.checkbox(&mut cfg.overlay_enabled, "Activar overlay");
            if self.shared.hotkey_failed.load(Ordering::Relaxed) {
                ui.label("Atención: otro programa ya usa Ctrl+Shift+F10; activa el overlay desde aquí.");
            }
            ui.add_enabled_ui(cfg.overlay_enabled, |ui| {
                ui.radio_value(&mut cfg.only_fullscreen, true, "Solo con un juego o app a pantalla completa");
                ui.radio_value(&mut cfg.only_fullscreen, false, "Siempre visible");
                ui.add_space(6.0);
                egui::Grid::new("overlay").num_columns(2).spacing([24.0, 10.0]).show(ui, |ui| {
                    ui.label("Posición");
                    let name = Corner::ALL.iter().find(|c| c.0 == cfg.corner).map_or("", |c| c.1);
                    egui::ComboBox::from_id_salt("corner").selected_text(name).show_ui(ui, |ui| {
                        for (c, n) in Corner::ALL {
                            ui.selectable_value(&mut cfg.corner, c, n);
                        }
                    });
                    ui.end_row();
                    ui.label("Tamaño");
                    ui.add(egui::Slider::new(&mut cfg.scale, 0.7..=2.5).step_by(0.1).suffix("×"));
                    ui.end_row();
                    ui.label("Opacidad del fondo");
                    ui.add(egui::Slider::new(&mut cfg.opacity, 0.0..=1.0).step_by(0.05));
                    ui.end_row();
                    ui.label("Mostrar");
                    ui.horizontal(|ui| {
                        ui.checkbox(&mut cfg.show_fps, "FPS");
                        ui.checkbox(&mut cfg.show_cpu, "CPU");
                        ui.checkbox(&mut cfg.show_gpu, "GPU");
                        ui.checkbox(&mut cfg.show_vram, "VRAM");
                        ui.checkbox(&mut cfg.show_ram, "RAM");
                    });
                    ui.end_row();
                });
            });
            ui.add_space(6.0);
            ui.label(
                RichText::new(
                    "Si un juego antiguo no muestra el overlay, ponlo en «ventana sin bordes»: \
                     la pantalla completa exclusiva tapa cualquier otra ventana.",
                )
                .color(MUTED),
            );
        });
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.label(heading("Lectura de sensores", 14.5));
            ui.horizontal(|ui| {
                ui.label("Actualizar cada");
                for (ms, n) in [(500, "0,5 s"), (1000, "1 s"), (2000, "2 s")] {
                    ui.selectable_value(&mut cfg.interval_ms, ms, n);
                }
            });
        });
        self.update_settings(ui, cfg);
    }
}

#[derive(Clone, Copy, PartialEq)]
enum WindowButton {
    Minimize,
    Maximize(bool),
    Close,
}

fn window_button(ui: &mut Ui, id: usize, rect: Rect, button: WindowButton, name: &str) {
    let r = ui.interact(rect, egui::Id::unique(("window", id)), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let t = ui.ctx().animate_bool_with_time(r.id, r.hovered() || r.has_focus(), 0.12);
    let hot = if button == WindowButton::Close { Color32::from_rgb(0xC4, 0x3A, 0x48) } else { GRID };
    let p = ui.painter();
    p.rect_filled(rect, 0.0, hot.gamma_multiply(t));
    let line = Stroke::new(1.3, MUTED.lerp_to_gamma(theme::INK, t));
    let (c, d) = (rect.center(), 5.0);
    match button {
        WindowButton::Minimize => {
            p.hline(c.x - d..=c.x + d, c.y, line);
        }
        WindowButton::Maximize(false) => {
            p.rect_stroke(Rect::from_center_size(c, vec2(2.0 * d, 2.0 * d)), 2.0, line, egui::StrokeKind::Middle);
        }
        WindowButton::Maximize(true) => {
            p.rect_stroke(Rect::from_center_size(c + vec2(-1.5, 1.5), vec2(8.0, 8.0)), 1.5, line, egui::StrokeKind::Middle);
            p.line(vec![c + vec2(-2.0, -5.0), c + vec2(5.0, -5.0), c + vec2(5.0, 2.0)], line);
        }
        WindowButton::Close => {
            for s in [-1.0, 1.0] {
                p.line_segment([c + vec2(-d, -d * s), c + vec2(d, d * s)], line);
            }
        }
    }
    if r.clicked() {
        ui.ctx().send_viewport_cmd(match button {
            WindowButton::Minimize => ViewportCommand::Minimized(true),
            WindowButton::Maximize(on) => ViewportCommand::Maximized(!on),
            WindowButton::Close => ViewportCommand::Close,
        });
    }
    r.on_hover_text(name);
}

/// Sin el marco de Windows, los bordes para cambiar el tamaño los pone Drimitor.
fn resize_edges(ui: &mut Ui, full: Rect) {
    use egui::{CursorIcon as C, ResizeDirection as D};
    if ui.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    let (l, r, t, b) = (full.left(), full.right(), full.top(), full.bottom());
    let (e, k) = (5.0, 12.0);
    let zone = |x0, y0, x1, y1| Rect::from_min_max(Pos2::new(x0, y0), Pos2::new(x1, y1));
    // Las esquinas van al final para quedar por encima de los lados.
    for (i, (rect, dir, cursor)) in [
        (zone(l, t, l + e, b), D::West, C::ResizeWest),
        (zone(r - e, t, r, b), D::East, C::ResizeEast),
        (zone(l, t, r, t + e), D::North, C::ResizeNorth),
        (zone(l, b - e, r, b), D::South, C::ResizeSouth),
        (zone(l, t, l + k, t + e), D::NorthWest, C::ResizeNorthWest),
        (zone(r - k, t, r, t + e), D::NorthEast, C::ResizeNorthEast),
        (zone(l, b - k, l + k, b), D::SouthWest, C::ResizeSouthWest),
        (zone(r - k, b - k, r, b), D::SouthEast, C::ResizeSouthEast),
    ]
    .into_iter()
    .enumerate()
    {
        let resp = ui.interact(rect, egui::Id::unique(("edge", i)), Sense::drag()).on_hover_cursor(cursor);
        if resp.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::BeginResize(dir));
        }
    }
}

fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().fill(SURFACE).corner_radius(8).inner_margin(14).show(ui, add).inner
}

fn cards(ui: &mut Ui, s: &Sample, info: &Info) {
    let num = |v: Option<f64>, unit: &str| v.map_or("n/d".to_string(), |v| format!("{v:.0} {unit}"));
    let g = &s.gpu;
    ui.columns(3, |c| {
        stat_card(&mut c[0], "CPU", CPU, &info.cpu, num(s.cpu_temp, "°C"),
            s.cpu_temp.and_then(|t| level(t, crate::CPU_LIMITS)), &[
                ("Uso", num(s.cpu_usage, "%")),
                ("Consumo", num(s.cpu_power, "W")),
                ("Frecuencia", num(s.cpu_mhz, "MHz")),
                ("Limitación térmica", match (s.cpu_temp, s.throttling) {
                    (None, _) => "n/d".into(),
                    (_, true) => "Sí".into(),
                    _ => "No".into(),
                }),
            ]);
        stat_card(&mut c[1], "GPU", GPU, &info.gpu, num(g.temp, "°C"),
            g.temp.and_then(|t| level(t, crate::GPU_LIMITS)), &[
                ("Uso", num(g.usage, "%")),
                ("Consumo", match (g.power, g.power_limit) {
                    (Some(p), Some(l)) => format!("{p:.0} / {l:.0} W"),
                    (p, _) => num(p, "W"),
                }),
                ("VRAM", match (g.vram_used, g.vram_total) {
                    (Some(u), Some(t)) => format!("{u:.1} / {t:.1} GB"),
                    _ => "n/d".into(),
                }),
                ("Frecuencia · ventilador", format!("{} · {}", num(g.core_mhz, "MHz"), num(g.fan, "%"))),
            ]);
        let both = |a: Option<f64>, b: Option<f64>, u: &str| match (a, b) {
            (Some(a), Some(b)) => format!("{a:.1} / {b:.1} {u}"),
            _ => "n/d".into(),
        };
        let ram_temps = match s.ram_temps.iter().map(|t| format!("{t:.0}")).collect::<Vec<_>>() {
            t if t.is_empty() => "n/d".to_string(),
            t => format!("{} °C", t.join(" / ")),
        };
        stat_card(&mut c[2], "RAM", RAM, &info.ram, format!("{:.0} %", s.ram_pct()), s.ram_temp().and_then(|t| level(t, crate::RAM_LIMITS)), &[
            ("En uso", format!("{:.1} / {:.1} GB", s.ram_used, s.ram_total)),
            ("Temperatura", ram_temps),
            ("Disco lect. / escr.", both(s.disk_read, s.disk_write, "MB/s")),
            ("Red bajada / subida", both(s.net_down, s.net_up, "Mb/s")),
        ]);
    });
}

#[allow(clippy::too_many_arguments)]
fn stat_card(
    ui: &mut Ui,
    title: &str,
    color: Color32,
    model: &str,
    hero: String,
    lvl: Option<crate::Level>,
    rows: &[(&str, String)],
) {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        ui.horizontal(|ui| {
            swatch(ui, color);
            ui.label(heading(title, 14.5));
            ui.add(egui::Label::new(RichText::new(model).color(MUTED).small()).truncate());
        });
        ui.horizontal(|ui| {
            ui.label(RichText::new(hero).size(32.0));
            if let Some(l) = lvl {
                ui.label(RichText::new(l.text).color(rgb(l.color)));
            }
        });
        for (k, v) in rows {
            ui.horizontal(|ui| {
                ui.label(RichText::new(*k).color(MUTED));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(v));
            });
        }
    });
}

fn swatch(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().rect_filled(r, 3.0, color);
}

fn nice_max(v: f64) -> f64 {
    [50.0, 100.0, 150.0, 200.0, 300.0, 400.0, 600.0].into_iter().find(|m| v <= *m).unwrap_or((v / 100.0).ceil() * 100.0)
}

fn chart(ui: &mut Ui, title: &str, unit: &str, min_top: f64, hist: &History, series: &[Series]) {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.label(heading(format!("{title} ({unit})"), 14.5));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                for (name, color, get) in series.iter().rev() {
                    let v = hist.last().and_then(|h| get(&h.1));
                    ui.label(format!("{name} {}", v.map_or("n/d".into(), |v| format!("{v:.0}"))));
                    swatch(ui, *color);
                }
            });
        });
        let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 130.0), Sense::hover());
        let plot = Rect::from_min_max(outer.min + vec2(32.0, 6.0), outer.max - vec2(6.0, 18.0));
        let p = ui.painter();
        let small = FontId::proportional(11.0);

        let peak = hist.iter().flat_map(|h| series.iter().filter_map(|s| s.2(&h.1))).fold(min_top, f64::max);
        let top = nice_max(peak);
        for i in 0..=2 {
            let f = i as f32 / 2.0;
            let y = egui::lerp(plot.bottom()..=plot.top(), f);
            p.hline(plot.x_range(), y, Stroke::new(1.0, GRID));
            p.text(Pos2::new(plot.left() - 6.0, y), Align2::RIGHT_CENTER, format!("{:.0}", top * f as f64), small.clone(), MUTED);
        }
        let y0 = plot.bottom() + 4.0;
        p.text(Pos2::new(plot.left(), y0), Align2::LEFT_TOP, "hace 5 min", small.clone(), MUTED);
        p.text(Pos2::new(plot.right(), y0), Align2::RIGHT_TOP, "ahora", small, MUTED);

        let Some(end) = hist.last().map(|h| h.0) else { return };
        let x_of = |t: Instant| plot.right() - (end - t).as_secs_f32() / HISTORY.as_secs_f32() * plot.width();
        let y_of = |v: f64| plot.bottom() - (v / top) as f32 * plot.height();
        let clip = p.with_clip_rect(plot.expand(2.0));
        for (_, color, get) in series {
            // Un hueco en los datos corta la línea en lugar de inventar valores.
            for run in hist.split(|h| get(&h.1).is_none()).filter(|r| !r.is_empty()) {
                let pts = run.iter().map(|h| Pos2::new(x_of(h.0), y_of(get(&h.1).unwrap_or(0.0)))).collect();
                clip.line(pts, Stroke::new(2.0, *color));
            }
        }

        if let Some(mouse) = resp.hover_pos() {
            let dist = |h: &(Instant, Sample)| (x_of(h.0) - mouse.x).abs();
            if let Some(h) = hist.iter().min_by(|a, b| dist(a).total_cmp(&dist(b))) {
                clip.vline(x_of(h.0), plot.y_range(), Stroke::new(1.0, MUTED));
                for (_, color, get) in series {
                    if let Some(v) = get(&h.1) {
                        clip.circle(Pos2::new(x_of(h.0), y_of(v)), 4.0, *color, Stroke::new(2.0, SURFACE));
                    }
                }
                resp.on_hover_ui_at_pointer(|ui| {
                    ui.label(RichText::new(format!("hace {} s", (end - h.0).as_secs())).color(MUTED));
                    for (name, color, get) in series {
                        ui.horizontal(|ui| {
                            swatch(ui, *color);
                            ui.label(format!("{name}  {}", get(&h.1).map_or("n/d".into(), |v| format!("{v:.1} {unit}"))));
                        });
                    }
                });
            }
        }
    });
}

fn cores(ui: &mut Ui, s: &Sample) {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(heading("Uso por hilo de CPU", 14.5));
        for row in s.cores.chunks(8).enumerate() {
            ui.columns(8, |cols| {
                for (i, (ui, c)) in cols.iter_mut().zip(row.1).enumerate() {
                    let t = c.temp.map_or(String::new(), |t| format!(" · {t:.0}°"));
                    ui.label(RichText::new(format!("{}   {:.0}%{t}", row.0 * 8 + i, c.usage)).small());
                    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 6.0), Sense::hover());
                    ui.painter().rect_filled(r, 3.0, GRID);
                    let mut fill = r;
                    fill.set_width(r.width() * (c.usage / 100.0).clamp(0.0, 1.0) as f32);
                    ui.painter().rect_filled(fill, 3.0, CPU);
                }
            });
        }
    });
}

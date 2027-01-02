//! Ventana principal.

use crate::config::Config;
use crate::editor::Editor;
use crate::pawnio::Status;
use crate::sensors::{HISTORY, Info, Sample};
use crate::theme::{self, ACCENT, heading};
use crate::update::{self, Phase};
use crate::{Shared, level, news, tray};
use eframe::egui::{self, Align2, Color32, FontId, Pos2, Rect, RichText, Sense, Stroke, Ui, ViewportCommand, vec2};
use std::sync::{Arc, Mutex};
use std::time::Instant;

pub const fn rgb(c: [u8; 3]) -> Color32 {
    Color32::from_rgb(c[0], c[1], c[2])
}
const CPU: Color32 = rgb(crate::CPU_COLOR);
const GPU: Color32 = rgb(crate::GPU_COLOR);
const RAM: Color32 = rgb(crate::RAM_COLOR);

/// Alto de la barra superior.
const BAR: f32 = 48.0;

/// Duración del descifrado de los textos al abrir, y retraso entre una pieza y la siguiente.
const REVEAL: f32 = 0.7;
const STAGGER: f32 = 0.12;

const INSTALL_CMD: &str = "winget install namazso.PawnIO";

#[derive(PartialEq)]
enum Tab {
    Panel,
    Sensors,
    Overlay,
    Settings,
}

pub struct App {
    shared: Arc<Shared>,
    tab: Tab,
    admin: bool,
    logo: egui::TextureHandle,
    minimize: bool,
    /// Ocultar la ventana en la próxima vuelta.
    hide: bool,
    /// Cerrar de verdad, aunque esté activado el segundo plano.
    quit: bool,
    news: bool,
    rounded: bool,
    /// Versión que el usuario prefirió dejar para luego.
    later: Option<String>,
    banner: Option<Phase>,
    editor: Editor,
    /// Inicio de la carga y momento en que llegaron los primeros datos.
    started: Instant,
    ready: Option<Instant>,
    motion: bool,
    /// Cambio de modo claro u oscuro en curso.
    wipe: Option<Wipe>,
}

type History = Vec<(Instant, Sample)>;
type Series = (&'static str, Color32, fn(&Sample) -> Option<f64>);

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, shared: Arc<Shared>, minimize: bool) -> Self {
        let news = {
            let c = shared.config.lock().unwrap();
            theme::set_light(c.light);
            c.seen != update::CURRENT
        };
        theme::apply(&cc.egui_ctx);
        let _ = shared.ctx.set(cc.egui_ctx.clone());
        Self {
            tab: Tab::Panel,
            admin: crate::is_admin(),
            logo: theme::logo(&cc.egui_ctx, true),
            minimize,
            hide: false,
            quit: false,
            news,
            rounded: false,
            later: None,
            banner: None,
            editor: Editor::default(),
            started: Instant::now(),
            ready: None,
            motion: theme::motion(),
            wipe: None,
            shared,
        }
    }
}

impl eframe::App for App {
    /// Corre también con la ventana minimizada u oculta.
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.hide) {
            tray::hide_window();
        }
        let close = ctx.input(|i| i.viewport().close_requested());
        if close && !self.quit && tray::ready() {
            let cfg = {
                let mut c = self.shared.config.lock().unwrap();
                if !c.tray {
                    return;
                }
                if std::mem::replace(&mut c.tray_hint, true) { None } else { Some(c.clone()) }
            };
            if let Some(cfg) = cfg {
                cfg.save();
                tray::hint();
            }
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            self.hide = true;
            ctx.request_repaint();
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let before = self.shared.config.lock().unwrap().clone();
        let mut cfg = before.clone();

        if std::mem::take(&mut self.minimize) {
            ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true));
            self.hide = cfg.tray && tray::ready();
            ui.ctx().request_repaint();
        }
        if !self.rounded {
            self.rounded = crate::round_corners(crate::TITLE);
        }
        let full = ui.max_rect();
        self.advance_wipe(ui.ctx(), &mut cfg, full);
        let (bar, body) = full.split_top_bottom_at_y(full.top() + BAR);
        ui.painter().rect_filled(full, 0.0, theme::page());
        self.title_bar(ui, bar, &mut cfg);
        ui.scope_builder(egui::UiBuilder::new().max_rect(body.shrink2(vec2(12.0, 10.0))), |ui| {
            self.update_banner(ui);
            egui::ScrollArea::vertical().auto_shrink(false).show(ui, |ui| match self.tab {
                Tab::Panel => self.panel(ui),
                Tab::Sensors => self.sensors(ui),
                Tab::Overlay => self.editor.show(ui, &mut cfg, &self.shared),
                Tab::Settings => self.settings(ui, &mut cfg),
            });
        });
        resize_edges(ui, full);
        if self.news && self.ready.is_some() && news::show(ui, &self.logo) {
            self.news = false;
            cfg.seen = update::CURRENT.into();
        }
        if let Some(w) = &self.wipe {
            w.paint(ui.ctx(), full);
        }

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
    /// Empieza el cambio de modo desde `origin`: primero hace falta una foto de lo que se ve.
    fn switch_mode(&mut self, ctx: &egui::Context, origin: Pos2) {
        if self.wipe.is_some() {
            return;
        }
        let photo = Arc::new(Mutex::new(None));
        if self.motion {
            let (slot, repaint) = (photo.clone(), ctx.clone());
            ctx.request_screenshot(move |image| {
                *slot.lock().unwrap() = Some(image);
                repaint.request_repaint();
            });
        }
        self.wipe = Some(Wipe { origin, asked: Instant::now(), photo, old: None });
        ctx.request_repaint();
    }

    fn advance_wipe(&mut self, ctx: &egui::Context, cfg: &mut Config, full: Rect) {
        let Some(w) = &mut self.wipe else { return };
        ctx.request_repaint();
        if let Some((_, start, size)) = &w.old {
            if start.elapsed().as_secs_f32() >= WIPE || *size != full.size() {
                self.wipe = None;
            }
            return;
        }
        let image = w.photo.lock().unwrap().take();
        // Si la foto no llega, el cambio se hace igual, sin transición.
        if image.is_none() && self.motion && w.asked.elapsed().as_millis() < 400 {
            return;
        }
        cfg.light = !cfg.light;
        theme::set_light(cfg.light);
        theme::style(ctx);
        match image {
            Some(image) => {
                let old = ctx.load_texture("wipe", image, egui::TextureOptions::LINEAR);
                w.old = Some((old, Instant::now(), full.size()));
            }
            None => self.wipe = None,
        }
    }

    /// Barra propia en lugar de la de Windows: logo, pestañas y botones de ventana.
    fn title_bar(&mut self, ui: &mut Ui, bar: Rect, cfg: &mut Config) {
        ui.painter().rect_filled(bar, 0.0, theme::surface());
        ui.painter().hline(bar.x_range(), bar.bottom(), Stroke::new(1.0, theme::grid()));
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
            (WindowButton::Mode, if cfg.light { "Cambiar a modo oscuro" } else { "Cambiar a modo claro" }),
        ]
        .into_iter()
        .enumerate()
        {
            let r = Rect::from_min_max(Pos2::new(right - 46.0, bar.top()), Pos2::new(right, bar.bottom()));
            right = r.left();
            if window_button(ui, id, r, button, name) {
                self.switch_mode(ui.ctx(), r.center());
            }
        }

        let content = Rect::from_min_max(bar.min + vec2(12.0, 0.0), Pos2::new(right - 10.0, bar.bottom()));
        let layout = egui::Layout::left_to_right(egui::Align::Center);
        ui.scope_builder(egui::UiBuilder::new().max_rect(content).layout(layout), |ui| {
            ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(32.0, 32.0)));
            ui.add(egui::Label::new(heading("Drimitor", 18.0)).selectable(false));
            ui.add_space(12.0);
            // Tono tranquilo: el azul queda para la acción principal de cada pantalla.
            ui.visuals_mut().selection.bg_fill = theme::grid();
            ui.visuals_mut().selection.stroke.color = theme::ink();
            ui.selectable_value(&mut self.tab, Tab::Panel, "Panel");
            ui.selectable_value(&mut self.tab, Tab::Sensors, "Sensores");
            ui.selectable_value(&mut self.tab, Tab::Overlay, "Overlay");
            ui.selectable_value(&mut self.tab, Tab::Settings, "Ajustes");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                // Acoplada a un lado, la ventana puede quedar muy angosta; sigue en su pestaña.
                if ui.available_width() > 140.0 {
                    ui.checkbox(&mut cfg.overlay_enabled, "Activar overlay").on_hover_text("Ctrl+Shift+F10");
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
        // La separación con lo de abajo también se despliega poco a poco.
        ui.add_space(-ui.spacing().item_spacing.y * (1.0 - t));
        // Hijo suelto: el sitio ya está reservado y no debe mover lo que sigue.
        let ui = &mut ui.new_child(egui::UiBuilder::new().max_rect(inner));
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        ui.multiply_opacity(t);
        ui.painter().rect_filled(inner, 10.0, theme::banner());
        ui.painter().rect_stroke(inner, 10.0, (1.0, ACCENT), egui::StrokeKind::Inside);
        let body = inner.shrink2(vec2(14.0, 10.0));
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
                        // Las dos líneas, centradas igual que los botones.
                        let line = |font: &FontId| ui.fonts_mut(|f| f.row_height(font));
                        let text = line(&theme::title(16.0)) + line(&FontId::proportional(14.0));
                        ui.spacing_mut().item_spacing.y = 3.0;
                        ui.add_space((body.height() - text - 3.0) / 2.0);
                        if let Some(e) = error {
                            ui.label(heading("No se pudo actualizar", 16.0));
                            ui.add(egui::Label::new(RichText::new(e).color(theme::muted())).truncate());
                            return;
                        }
                        ui.label(heading(format!("Hay una versión nueva: Drimitor {}", r.version), 16.0));
                        let first = r.notes.lines().filter(|l| !l.starts_with('#')).map(|l| l.trim_start_matches(['-', '*', ' ']))
                            .find(|l| !l.is_empty()).unwrap_or("Incluye mejoras y correcciones.");
                        let l = ui.add(egui::Label::new(RichText::new(first).color(theme::muted())).truncate());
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
                ui.label(RichText::new("Drimitor se cerrará y volverá a abrirse solo.").color(theme::muted()));
            }
        });
    }

    fn update_settings(&mut self, ui: &mut Ui, cfg: &mut Config) {
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.add(egui::Image::new(&self.logo).fit_to_exact_size(vec2(44.0, 44.0)));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(heading("Drimitor", 16.0));
                    ui.label(RichText::new(format!("Versión {}", update::CURRENT)).color(theme::muted()));
                });
            });
            ui.add_space(4.0);
            ui.checkbox(&mut cfg.check_updates, "Avisarme cuando haya una versión nueva");
            let phase = self.shared.update.lock().unwrap().clone();
            let busy = matches!(phase, Phase::Checking | Phase::Downloading(..) | Phase::Installing);
            ui.horizontal_wrapped(|ui| {
                if ui.add_enabled(!busy, egui::Button::new("Buscar ahora")).clicked() {
                    self.later = None;
                    update::check(&self.shared, true);
                }
                if ui.button("Ver novedades").clicked() {
                    self.news = true;
                }
                let status = match phase {
                    Phase::Checking => "Buscando…".to_string(),
                    Phase::UpToDate => "Tienes la última versión.".into(),
                    Phase::Available(r) => format!("Disponible la versión {}.", r.version),
                    Phase::Error(e) | Phase::Failed(_, e) => e,
                    _ => String::new(),
                };
                ui.label(RichText::new(status).color(theme::ice()));
            });
        });
    }

    fn panel(&mut self, ui: &mut Ui) {
        let (now, history, info, status) = {
            let st = self.shared.state.lock().unwrap();
            let h: History = st.history.iter().cloned().collect();
            (st.now.clone(), h, st.info.clone(), st.temp_status.clone())
        };
        if history.is_empty() {
            self.loading(ui);
            return;
        }
        self.temp_notice(ui, &status);
        if self.ready.is_none() && !ui.input(|i| i.viewport().minimized.unwrap_or(false)) {
            self.ready = Some(Instant::now());
        }
        let age = match self.ready {
            Some(t) if self.motion => t.elapsed().as_secs_f32(),
            _ => f32::INFINITY,
        };
        if age < REVEAL + 2.0 * STAGGER {
            ui.ctx().request_repaint();
        }
        summary(ui, &now, &info, age);

        const TALL: f32 = 280.0;
        let gap = ui.spacing().item_spacing;
        split(ui, 0.58, TALL, |ui| {
            chart(ui, "Temperatura", "°C", TALL, &history, &[
                ("CPU", CPU, |s| s.cpu_temp),
                ("GPU", GPU, |s| s.gpu.temp),
                ("RAM", RAM, |s| s.ram_temp()),
            ]);
        }, |ui| {
            let half = (TALL - gap.y) / 2.0;
            chart(ui, "Uso", "%", half, &history, &[
                ("CPU", CPU, |s| s.cpu_usage),
                ("GPU", GPU, |s| s.gpu.usage),
                ("RAM", RAM, |s| Some(s.ram_pct())),
            ]);
            chart(ui, "Consumo", "W", half, &history, &[
                ("CPU", CPU, |s| s.cpu_power),
                ("GPU", GPU, |s| s.gpu.power),
            ]);
        });
        cores(ui, &now);
    }

    /// Mientras llega la primera lectura.
    fn loading(&self, ui: &mut Ui) {
        let age = if self.motion { self.started.elapsed().as_secs_f32() } else { f32::INFINITY };
        let c = ui.max_rect().center() - vec2(0.0, 30.0);
        let logo = Rect::from_center_size(c - vec2(0.0, 52.0), vec2(48.0, 48.0));
        egui::Image::new(&self.logo).paint_at(ui, logo);
        let p = ui.painter();
        for (text, font, color, y, start) in [
            ("Drimitor", theme::title(34.0), theme::ink(), 0.0, 0.0),
            ("Leyendo sensores…", FontId::proportional(14.0), theme::muted(), 34.0, 0.15),
        ] {
            // Parte siempre del mismo borde, para que no tiemble al cambiar las letras.
            let width = p.layout_no_wrap(text.into(), font.clone(), color).size().x;
            let shown = theme::decode(text, (age - start) / REVEAL);
            p.text(c + vec2(-width / 2.0, y), Align2::LEFT_CENTER, shown, font, color);
        }
        if self.motion {
            let area = Rect::from_center_size(c + vec2(0.0, 72.0), vec2(230.0, 14.0));
            theme::working(&mut ui.new_child(egui::UiBuilder::new().max_rect(area)), age as f64);
            ui.ctx().request_repaint();
        }
    }

    /// Explica qué falta para leer la temperatura de la CPU.
    fn temp_notice(&mut self, ui: &mut Ui, status: &Status) {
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
                            self.quit = true;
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
            ui.label(RichText::new("Mínimos y máximos desde que se abrió el programa").color(theme::muted()));
            if ui.button("Reiniciar").clicked() {
                self.shared.state.lock().unwrap().extremes.clear();
            }
        });
        let fmt = |v: Option<f64>, unit: &str| match v {
            Some(v) if matches!(unit, "MHz" | "%" | "°C" | "FPS") => format!("{v:.0} {unit}"),
            Some(v) => format!("{v:.1} {unit}"),
            None => "n/d".into(),
        };
        let rows: Vec<Reading> = rows.into_iter().enumerate().map(|(i, (group, name, value, unit))| {
            let e = extremes.get(i).copied().flatten();
            let cells = [value, e.map(|e| e.0), e.map(|e| e.1)].map(|v| fmt(v, unit));
            Reading { group, name, known: value.is_some() || e.is_some(), cells }
        }).collect();
        let of = |group: &str| rows.iter().filter(|r| r.group == group).collect::<Vec<_>>();
        ui.columns(2, |c| {
            table(&mut c[0], "CPU", Some(CPU), &of("CPU"));
            table(&mut c[0], "GPU", Some(GPU), &of("GPU"));
            table(&mut c[1], "RAM", Some(RAM), &of("RAM"));
            table(&mut c[1], "Disco", None, &of("Disco"));
            table(&mut c[1], "Red", None, &of("Red"));
        });
        let (usage, temps): (Vec<_>, Vec<_>) = of("Hilos").into_iter().partition(|r| r.name.ends_with("uso"));
        ui.columns(2, |c| {
            if temps.iter().any(|r| r.known) {
                table(&mut c[0], "Uso por hilo", None, &usage);
                table(&mut c[1], "Temperatura por hilo", None, &temps);
            } else {
                // Sin temperaturas que mostrar, los usos ocupan las dos columnas.
                let (a, b) = usage.split_at(usage.len().div_ceil(2));
                table(&mut c[0], "Uso por hilo", None, a);
                table(&mut c[1], "Uso por hilo", None, b);
            }
        });
    }

    fn settings(&mut self, ui: &mut Ui, cfg: &mut Config) {
        ui.columns(2, |c| {
            card(&mut c[0], |ui| {
                ui.set_width(ui.available_width());
                ui.label(heading("Lectura de sensores", 16.0));
                ui.add(egui::Label::new(RichText::new("Cada cuánto se actualizan los datos. Un intervalo mayor trabaja menos.").color(theme::muted())).wrap());
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    for (ms, n) in [(500, "0,5 s"), (1000, "1 s"), (2000, "2 s")] {
                        ui.selectable_value(&mut cfg.interval_ms, ms, n);
                    }
                });
            });
            card(&mut c[0], |ui| {
                ui.set_width(ui.available_width());
                ui.label(heading("Apariencia", 16.0));
                ui.horizontal(|ui| {
                    for (light, name) in [(false, "Oscuro"), (true, "Claro")] {
                        let r = ui.selectable_label(cfg.light == light, name);
                        if r.clicked() && cfg.light != light {
                            self.switch_mode(ui.ctx(), r.rect.center());
                        }
                    }
                });
            });
            self.update_settings(&mut c[1], cfg);
            card(&mut c[1], |ui| {
                ui.set_width(ui.available_width());
                ui.label(heading("Al cerrar la ventana", 16.0));
                ui.checkbox(&mut cfg.tray, "Seguir en segundo plano");
                let text = "Drimitor queda en los iconos ocultos, junto al reloj, y el overlay sigue funcionando.";
                ui.add(egui::Label::new(RichText::new(text).color(theme::muted())).halign(egui::Align::Min).wrap());
            });
        });
    }
}

/// Una fila de la tabla de sensores: actual, mínimo y máximo ya escritos.
struct Reading {
    group: &'static str,
    name: String,
    known: bool,
    cells: [String; 3],
}

/// Tabla de un grupo; los números van a la derecha para compararlos de un vistazo.
fn table(ui: &mut Ui, title: &str, color: Option<Color32>, rows: &[&Reading]) {
    const COL: f32 = 80.0;
    let line = |ui: &mut Ui, name: &dyn Fn(&mut Ui), cells: [&str; 3], color: Color32| {
        ui.horizontal(|ui| {
            let name_width = ui.available_width() - 3.0 * COL;
            let size = vec2(name_width, 26.0);
            ui.allocate_ui_with_layout(size, egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_size(size);
                name(ui);
            });
            for (i, c) in cells.into_iter().enumerate() {
                let size = vec2(COL, 26.0);
                ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.set_min_size(size);
                    // El valor actual manda; los extremos acompañan.
                    ui.label(RichText::new(c).color(if i == 0 { color } else { theme::muted() }));
                });
            }
        });
    };
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        line(ui, &|ui| {
            if let Some(c) = color {
                swatch(ui, c);
                ui.add_space(8.0);
            }
            ui.label(heading(title, 16.0));
        }, ["Actual", "Mínimo", "Máximo"], theme::muted());
        for r in rows {
            let name = |ui: &mut Ui| {
                let short = r.name.split(" · ").next().unwrap_or_default();
                ui.add(egui::Label::new(short).truncate());
            };
            let color = if r.known { theme::ink() } else { theme::muted() };
            line(ui, &name, r.cells.each_ref().map(String::as_str), color);
        }
    });
}

/// Duración del barrido entre modos.
const WIPE: f32 = 0.6;

/// Transición entre modos: el nuevo se abre en círculo desde `origin` sobre una foto del anterior.
struct Wipe {
    origin: Pos2,
    asked: Instant,
    photo: Arc<Mutex<Option<Arc<egui::ColorImage>>>>,
    /// Foto del modo anterior, inicio del barrido y tamaño de la ventana en ese momento.
    old: Option<(egui::TextureHandle, Instant, egui::Vec2)>,
}

impl Wipe {
    fn paint(&self, ctx: &egui::Context, full: Rect) {
        let Some((old, start, _)) = &self.old else { return };
        let t = (start.elapsed().as_secs_f32() / WIPE).min(1.0);
        let ease = t * t * (3.0 - 2.0 * t);
        let far = [full.left_top(), full.right_top(), full.left_bottom(), full.right_bottom()]
            .into_iter().map(|p| p.distance(self.origin)).fold(0.0, f32::max);
        let layer = egui::LayerId::new(egui::Order::Debug, egui::Id::unique("wipe"));
        ctx.layer_painter(layer).add(ring(self.origin, far * ease, far * 1.1 + 10.0, full, old.id()));
    }
}

/// La foto con un agujero redondo de borde suave; `outer` debe quedar fuera de la ventana.
fn ring(c: Pos2, hole: f32, outer: f32, full: Rect, photo: egui::TextureId) -> egui::Mesh {
    const SIDES: u32 = 128;
    let mut mesh = egui::Mesh::with_texture(photo);
    for i in 0..=SIDES {
        let dir = egui::Vec2::angled(i as f32 * std::f32::consts::TAU / SIDES as f32);
        for (r, color) in [(hole, Color32::TRANSPARENT), (hole + 1.5, Color32::WHITE), (outer.max(hole + 2.0), Color32::WHITE)] {
            let pos = c + dir * r;
            let uv = ((pos - full.min) / full.size()).to_pos2();
            mesh.vertices.push(egui::epaint::Vertex { pos, uv, color });
        }
        if i > 0 {
            let (a, b) = (3 * (i - 1), 3 * i);
            for k in 0..2 {
                mesh.add_triangle(a + k, a + k + 1, b + k);
                mesh.add_triangle(b + k, a + k + 1, b + k + 1);
            }
        }
    }
    mesh
}

#[derive(Clone, Copy, PartialEq)]
enum WindowButton {
    Mode,
    Minimize,
    Maximize(bool),
    Close,
}

/// Devuelve si se pulsó el botón de modo; los demás actúan solos.
fn window_button(ui: &mut Ui, id: usize, rect: Rect, button: WindowButton, name: &str) -> bool {
    let r = ui.interact(rect, egui::Id::unique(("window", id)), Sense::click());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let t = ui.ctx().animate_bool_with_time(r.id, r.hovered() || r.has_focus(), 0.12);
    let hot = if button == WindowButton::Close { Color32::from_rgb(0xC4, 0x3A, 0x48) } else { theme::grid() };
    let p = ui.painter();
    p.rect_filled(rect, 0.0, hot.gamma_multiply(t));
    let front = if button == WindowButton::Close { Color32::WHITE } else { theme::ink() };
    let line = Stroke::new(1.3, theme::muted().lerp_to_gamma(front, t));
    let (c, d) = (rect.center(), 5.0);
    match button {
        // Se dibuja el modo al que se cambia: sol en oscuro, luna en claro.
        WindowButton::Mode if theme::light() => {
            p.circle_filled(c, 7.0, line.color);
            p.circle_filled(c + vec2(3.5, -2.5), 6.0, theme::surface().lerp_to_gamma(theme::grid(), t));
        }
        WindowButton::Mode => {
            p.circle_stroke(c, 3.5, line);
            for i in 0..8 {
                let v = egui::Vec2::angled(i as f32 * std::f32::consts::TAU / 8.0);
                p.line_segment([c + v * 6.0, c + v * 8.0], line);
            }
        }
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
    let clicked = r.clicked();
    if clicked && button != WindowButton::Mode {
        ui.ctx().send_viewport_cmd(match button {
            WindowButton::Minimize => ViewportCommand::Minimized(true),
            WindowButton::Maximize(on) => ViewportCommand::Maximized(!on),
            WindowButton::Mode | WindowButton::Close => ViewportCommand::Close,
        });
    }
    r.on_hover_text(name);
    clicked && button == WindowButton::Mode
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

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().fill(theme::surface()).corner_radius(8).inner_margin(14).show(ui, add).inner
}

/// Reparte el ancho en dos zonas de igual alto; `left` es la fracción de la primera.
fn split(ui: &mut Ui, left: f32, height: f32, a: impl FnOnce(&mut Ui), b: impl FnOnce(&mut Ui)) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    let gap = ui.spacing().item_spacing.x;
    let (l, r) = rect.split_left_right_at_fraction(left);
    let (l, r) = (l.with_max_x(l.right() - gap / 2.0), r.with_min_x(r.left() + gap / 2.0));
    a(&mut ui.new_child(egui::UiBuilder::new().id_salt("a").max_rect(l)));
    b(&mut ui.new_child(egui::UiBuilder::new().id_salt("b").max_rect(r)));
}

/// Lo principal de un vistazo: las tres piezas sobre una misma superficie.
fn summary(ui: &mut Ui, s: &Sample, info: &Info, age: f32) {
    let num = |v: Option<f64>, unit: &str| v.map_or("n/d".to_string(), |v| format!("{v:.0} {unit}"));
    let both = |a: Option<f64>, b: Option<f64>, u: &str| match (a, b) {
        (Some(a), Some(b)) => format!("{a:.1} / {b:.1} {u}"),
        _ => "n/d".into(),
    };
    let g = &s.gpu;
    let ram_temps = match s.ram_temps.iter().map(|t| format!("{t:.0}")).collect::<Vec<_>>() {
        t if t.is_empty() => "n/d".to_string(),
        t => format!("{} °C", t.join(" / ")),
    };
    egui::Frame::new().fill(theme::surface()).corner_radius(10).inner_margin(egui::Margin::symmetric(18, 16)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 36.0;
        ui.columns(3, |c| {
            part(&mut c[0], "CPU", (age - 0.0 * STAGGER) / REVEAL, CPU, &info.cpu, s.cpu_temp, s.cpu_usage,
                s.cpu_temp.and_then(|t| level(t, crate::CPU_LIMITS)), &[
                    ("Consumo", num(s.cpu_power, "W")),
                    ("Frecuencia", num(s.cpu_mhz, "MHz")),
                    ("Limitación térmica", match (s.cpu_temp, s.throttling) {
                        (None, _) => "n/d".into(),
                        (_, true) => "Sí".into(),
                        _ => "No".into(),
                    }),
                ]);
            part(&mut c[1], "GPU", (age - 1.0 * STAGGER) / REVEAL, GPU, &info.gpu, g.temp, g.usage,
                g.temp.and_then(|t| level(t, crate::GPU_LIMITS)), &[
                    ("Consumo", match (g.power, g.power_limit) {
                        (Some(p), Some(l)) => format!("{p:.0} / {l:.0} W"),
                        (p, _) => num(p, "W"),
                    }),
                    ("Frecuencia", num(g.core_mhz, "MHz")),
                    ("Ventilador", num(g.fan, "%")),
                    ("VRAM", both(g.vram_used, g.vram_total, "GB")),
                ]);
            // En la RAM importa cuánta queda; su temperatura va como un dato más.
            part(&mut c[2], "RAM", (age - 2.0 * STAGGER) / REVEAL, RAM, &info.ram, None, Some(s.ram_pct()),
                s.ram_temp().and_then(|t| level(t, crate::RAM_LIMITS)), &[
                    ("En uso", format!("{:.1} / {:.1} GB", s.ram_used, s.ram_total)),
                    ("Temperatura", ram_temps),
                    ("Disco lect. / escr.", both(s.disk_read, s.disk_write, "MB/s")),
                    ("Red bajada / subida", both(s.net_down, s.net_up, "Mb/s")),
                ]);
        });
    });
}

/// Una pieza: la temperatura en grande (o el uso, si no hay), el medidor de uso y el detalle.
#[allow(clippy::too_many_arguments)]
fn part(
    ui: &mut Ui,
    title: &str,
    t: f32,
    color: Color32,
    model: &str,
    temp: Option<f64>,
    usage: Option<f64>,
    lvl: Option<crate::Level>,
    rows: &[(&str, String)],
) {
    ui.spacing_mut().item_spacing = vec2(8.0, 4.0);
    ui.horizontal(|ui| {
        ui.label(heading(title, 16.0));
        ui.add(egui::Label::new(RichText::new(theme::decode(model, t)).color(theme::muted()).size(12.5)).truncate());
    });
    let percent = usage.map_or("n/d".to_string(), |v| format!("{v:.0}"));
    let (hero, unit) = match temp {
        Some(t) => (format!("{t:.0}"), "°C"),
        None => (percent.clone(), "% de uso"),
    };
    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
    r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, format!("{title}: {hero} {unit}")));
    let p = ui.painter();
    let base = rect.bottom() - 2.0;
    let n = p.text(Pos2::new(rect.left() - 2.0, base), Align2::LEFT_BOTTOM, theme::decode(&hero, t), theme::title(50.0), theme::ink());
    let u = p.text(Pos2::new(n.right() + 6.0, base - 8.0), Align2::LEFT_BOTTOM, unit, FontId::proportional(18.0), theme::muted());
    // El aviso espera al número definitivo.
    if let Some(l) = lvl.filter(|_| t >= 1.0) {
        p.text(Pos2::new(u.right() + 12.0, base - 8.0), Align2::LEFT_BOTTOM, l.text, theme::title(16.0), theme::readable(rgb(l.color)));
    }
    theme::meter(ui, usage.unwrap_or(0.0) as f32 / 100.0 * t.clamp(0.0, 1.0), color);
    ui.add_space(6.0);
    let use_row = temp.map(|_| ("Uso", format!("{percent}{}", if usage.is_some() { " %" } else { "" })));
    for (k, v) in use_row.iter().chain(rows) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(*k).color(theme::muted()));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(RichText::new(theme::decode(v, t)).color(if v == "n/d" { theme::muted() } else { theme::ink() }));
            });
        });
    }
}

fn swatch(ui: &mut Ui, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(10.0, 10.0), Sense::hover());
    ui.painter().rect_filled(r, 3.0, color);
}

fn nice_max(v: f64) -> f64 {
    [50.0, 100.0, 150.0, 200.0, 300.0, 400.0, 600.0].into_iter().find(|m| v <= *m).unwrap_or((v / 100.0).ceil() * 100.0)
}

/// Tramo de tiempo visible: crece con los datos, para no empezar con la gráfica casi vacía.
fn span(age: f32) -> (f32, &'static str) {
    match age {
        a if a <= 60.0 => (60.0, "hace 1 min"),
        a if a <= 120.0 => (120.0, "hace 2 min"),
        _ => (HISTORY.as_secs_f32(), "hace 5 min"),
    }
}

/// Separa las etiquetas que quedarían encimadas, sin salirse de `min..=max`.
fn spread(ys: &mut [f32], step: f32, min: f32, max: f32) {
    let mut order: Vec<usize> = (0..ys.len()).collect();
    order.sort_by(|a, b| ys[*a].total_cmp(&ys[*b]));
    let mut floor = min;
    for &i in &order {
        ys[i] = ys[i].max(floor);
        floor = ys[i] + step;
    }
    let mut ceil = max;
    for &i in order.iter().rev() {
        ys[i] = ys[i].min(ceil);
        ceil = ys[i] - step;
    }
}

fn chart(ui: &mut Ui, title: &str, unit: &str, height: f32, hist: &History, series: &[Series]) {
    card(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 4.0;
        let top_y = ui.cursor().top();
        ui.horizontal(|ui| {
            ui.label(heading(title, 16.0));
            ui.label(RichText::new(unit).color(theme::muted()));
            let missing: Vec<_> = series.iter().filter(|s| hist.last().is_none_or(|h| s.2(&h.1).is_none())).map(|s| s.0).collect();
            if !missing.is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("Sin lectura: {}", missing.join(", "))).color(theme::muted()).size(12.5));
                });
            }
        });
        // Lo que queda de la tarjeta, descontando sus márgenes.
        let left = height - 28.0 - (ui.cursor().top() - top_y);
        let (outer, resp) = ui.allocate_exact_size(vec2(ui.available_width(), left), Sense::hover());
        let plot = Rect::from_min_max(outer.min + vec2(30.0, 6.0), outer.max - vec2(70.0, 18.0));
        let p = ui.painter();
        let small = FontId::proportional(12.0);
        let min_top = 100.0;

        let peak = hist.iter().flat_map(|h| series.iter().filter_map(|s| s.2(&h.1))).fold(min_top, f64::max);
        let top = nice_max(peak);
        for i in 0..=2 {
            let f = i as f32 / 2.0;
            let y = egui::lerp(plot.bottom()..=plot.top(), f);
            p.hline(plot.x_range(), y, Stroke::new(1.0, theme::grid()));
            p.text(Pos2::new(plot.left() - 6.0, y), Align2::RIGHT_CENTER, format!("{:.0}", top * f as f64), small.clone(), theme::muted());
        }
        let age = hist.first().zip(hist.last()).map_or(0.0, |(a, b)| (b.0 - a.0).as_secs_f32());
        let (seconds, ago) = span(age);
        let y0 = plot.bottom() + 4.0;
        p.text(Pos2::new(plot.left(), y0), Align2::LEFT_TOP, ago, small.clone(), theme::muted());
        p.text(Pos2::new(plot.right(), y0), Align2::RIGHT_TOP, "ahora", small, theme::muted());

        let Some(end) = hist.last().map(|h| h.0) else { return };
        let x_of = |t: Instant| plot.right() - (end - t).as_secs_f32() / seconds * plot.width();
        let y_of = |v: f64| plot.bottom() - (v / top) as f32 * plot.height();
        let clip = p.with_clip_rect(plot.expand(2.0));
        for (_, color, get) in series {
            // Un hueco en los datos corta la línea en lugar de inventar valores.
            for run in hist.split(|h| get(&h.1).is_none()).filter(|r| !r.is_empty()) {
                let pts = run.iter().map(|h| Pos2::new(x_of(h.0), y_of(get(&h.1).unwrap_or(0.0)))).collect();
                clip.line(pts, Stroke::new(2.0, *color));
            }
        }
        // El nombre y el valor van junto al final de cada línea, en vez de una leyenda aparte.
        let last: Vec<_> = series.iter().filter_map(|s| hist.last().and_then(|h| s.2(&h.1)).map(|v| (s.0, s.1, v))).collect();
        let mut ys: Vec<f32> = last.iter().map(|l| y_of(l.2)).collect();
        spread(&mut ys, 16.0, plot.top(), plot.bottom() + 6.0);
        for ((name, color, v), y) in last.into_iter().zip(ys) {
            p.circle_filled(Pos2::new(plot.right(), y_of(v)), 3.5, color);
            p.line_segment([Pos2::new(plot.right(), y_of(v)), Pos2::new(plot.right() + 14.0, y)], Stroke::new(1.0, color));
            p.text(Pos2::new(plot.right() + 20.0, y), Align2::LEFT_CENTER, format!("{name} {v:.0}"), FontId::proportional(13.0), theme::ink());
        }

        if let Some(mouse) = resp.hover_pos() {
            let dist = |h: &(Instant, Sample)| (x_of(h.0) - mouse.x).abs();
            if let Some(h) = hist.iter().min_by(|a, b| dist(a).total_cmp(&dist(b))) {
                clip.vline(x_of(h.0), plot.y_range(), Stroke::new(1.0, theme::muted()));
                for (_, color, get) in series {
                    if let Some(v) = get(&h.1) {
                        clip.circle(Pos2::new(x_of(h.0), y_of(v)), 4.0, *color, Stroke::new(2.0, theme::surface()));
                    }
                }
                resp.on_hover_ui_at_pointer(|ui| {
                    ui.label(RichText::new(format!("hace {} s", (end - h.0).as_secs())).color(theme::muted()));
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
        ui.horizontal(|ui| {
            ui.label(heading("Uso por hilo de CPU", 16.0));
            ui.label(RichText::new("%").color(theme::muted()));
        });
        let small = FontId::proportional(12.0);
        for (row, chunk) in s.cores.chunks(16).enumerate() {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 92.0), Sense::hover());
            // El ancho se reparte siempre entre 16, para que las filas queden alineadas.
            let n = s.cores.len().min(16) as f32;
            let (gap, p) = (8.0, ui.painter());
            let w = (rect.width() - gap * (n - 1.0)) / n;
            for (i, c) in chunk.iter().enumerate() {
                let x = rect.left() + i as f32 * (w + gap);
                let bar = Rect::from_min_max(Pos2::new(x, rect.top() + 18.0), Pos2::new(x + w, rect.bottom() - 18.0));
                p.rect_filled(bar, 4.0, theme::grid().gamma_multiply(0.6));
                let h = bar.height() * (c.usage / 100.0).clamp(0.0, 1.0) as f32;
                p.rect_filled(bar.with_min_y(bar.bottom() - h.max(2.0)), 4.0, CPU);
                p.text(Pos2::new(bar.center().x, rect.top()), Align2::CENTER_TOP, format!("{:.0}", c.usage), small.clone(), theme::ink());
                let name = (row * 16 + i).to_string();
                p.text(Pos2::new(bar.center().x, rect.bottom()), Align2::CENTER_BOTTOM, &name, small.clone(), theme::muted());
                let zone = Rect::from_min_max(Pos2::new(x, rect.top()), Pos2::new(x + w, rect.bottom()));
                let temp = c.temp.map_or(String::new(), |t| format!(", {t:.0} °C"));
                let text = format!("Hilo {name}: {:.0} %{temp}", c.usage);
                let r = ui.interact(zone, ui.scope_id().with(("hilo", row, i)), Sense::hover());
                r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
                r.on_hover_text(text);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn labels_do_not_overlap() {
        let mut ys = [50.0, 51.0, 100.0];
        spread(&mut ys, 16.0, 0.0, 100.0);
        assert_eq!(ys, [50.0, 66.0, 100.0]);
        let mut ys = [99.0, 98.0, 100.0];
        spread(&mut ys, 16.0, 0.0, 100.0);
        assert_eq!(ys, [84.0, 68.0, 100.0]);
    }
}

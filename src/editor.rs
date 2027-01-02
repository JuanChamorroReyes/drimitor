//! Pestaña «Overlay»: una pantalla en miniatura para elegir el sitio y el overlay
//! ampliado para ordenar los datos, todo arrastrando.

use crate::Shared;
use crate::config::Config;
use crate::pet::{self, Follow, Player, Step};
use crate::layout::{self, Block, Item, Rows, Target};
use crate::sensors::Sample;
use crate::theme::{self, ACCENT, ICE, INK, MUTED, PAGE, heading};
use crate::ui::{card, rgb};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Id, Key, Painter, Pos2, Rect, Response, RichText, Sense, Stroke,
    StrokeKind, Ui, Vec2, pos2, vec2,
};
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const DANGER: Color32 = Color32::from_rgb(0xFF, 0x7A, 0x7A);
/// La textura entera.
const FULL: Rect = Rect { min: Pos2::ZERO, max: pos2(1.0, 1.0) };
const TEST: Duration = Duration::from_secs(6);

struct Drag {
    items: Vec<Item>,
    /// Salió del propio overlay: soltarlo fuera lo quita.
    from_block: bool,
}

#[derive(Default)]
pub struct Editor {
    drag: Option<Drag>,
    /// Punto por el que se agarró el overlay en la miniatura.
    grab: Vec2,
    undo: Vec<(Rows, [f32; 2])>,
    player: Player,
    /// Dónde quedó la miniatura y cuánto se redujo.
    screen: Option<(Rect, f32)>,
    pet_grab: Vec2,
    /// Cuadro de la animación ya cargado, y de qué animación es.
    shown: Option<(Arc<pet::Animation>, usize, egui::TextureHandle)>,
    /// Exigencia fingida, para ver cómo reacciona la animación.
    pretend: Option<f32>,
}

impl Editor {
    pub fn show(&mut self, ui: &mut Ui, cfg: &mut Config, shared: &Arc<Shared>) {
        let now = shared.state.lock().unwrap().now.clone();
        let step = self.play(ui, cfg, shared, &now);
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            let side = 300.0;
            ui.horizontal_top(|ui| {
                let w = ui.available_width() - side - 20.0;
                ui.vertical(|ui| {
                    ui.set_width(w);
                    ui.label(heading("Posición en la pantalla", 16.0));
                    ui.label(RichText::new("Arrastra el overlay o haz clic donde lo quieras.").color(theme::muted()));
                    self.screen(ui, cfg, &now);
                    if let (true, Some(s)) = (cfg.pet, &step) {
                        self.pet_on_screen(ui, cfg, s);
                    }
                });
                ui.add_space(10.0);
                ui.vertical(|ui| {
                    ui.set_width(side);
                    options(ui, cfg, shared);
                });
            });
        });
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            self.data(ui, cfg, &now);
        });
        card(ui, |ui| {
            ui.set_width(ui.available_width());
            self.pet(ui, cfg, shared, step.as_ref());
        });
        ui.label(
            RichText::new(
                "Si un juego antiguo no muestra el overlay, ponlo en «ventana sin bordes»: \
                 la pantalla completa exclusiva tapa cualquier otra ventana.",
            )
            .color(theme::muted()),
        );
    }

    fn remember(&mut self, cfg: &Config) {
        self.undo.push((cfg.rows.clone(), cfg.pos));
        if self.undo.len() > 50 {
            self.undo.remove(0);
        }
    }

    fn set_rows(&mut self, cfg: &mut Config, rows: Rows) {
        if rows != cfg.rows {
            self.remember(cfg);
            cfg.rows = rows;
        }
    }

    /// Avanza la animación y deja cargado el cuadro que toca.
    fn play(&mut self, ui: &Ui, cfg: &Config, shared: &Shared, now: &Sample) -> Option<Step> {
        let Some(a) = shared.pet.lock().unwrap().animation.clone() else {
            self.shown = None;
            return None;
        };
        let step = self.player.step(&a, self.pretend.unwrap_or_else(|| cfg.pet_follow.load(now)));
        match &mut self.shown {
            Some((of, frame, _)) if Arc::ptr_eq(of, &a) && *frame == step.frame => {}
            Some((of, frame, texture)) => {
                texture.set(a.egui_image(step.frame), egui::TextureOptions::LINEAR);
                (*of, *frame) = (a, step.frame);
            }
            None => {
                let t = ui.ctx().load_texture("pet", a.egui_image(step.frame), egui::TextureOptions::LINEAR);
                self.shown = Some((a, step.frame, t));
            }
        }
        ui.ctx().request_repaint_after(step.next);
        Some(step)
    }

    /// La animación en la miniatura, que también se arrastra.
    fn pet_on_screen(&mut self, ui: &mut Ui, cfg: &mut Config, step: &Step) {
        let (Some((a, _, texture)), Some((screen, zoom))) = (&self.shown, self.screen) else { return };
        let area = screen.shrink(layout::MARGIN * zoom);
        let size = Vec2::from(a.fit(cfg.pet_size)) * zoom;
        let free = (area.size() - size).max(Vec2::splat(0.01));
        let rect = Rect::from_min_size(area.min + free * Vec2::from(cfg.pet_pos), size);
        let id = Id::unique("pet-position");
        let r = ui.interact(rect.expand(3.0).intersect(screen), id, Sense::drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Mover la animación"));
        if r.drag_started() {
            self.pet_grab = ui.input(|i| i.pointer.press_origin()).map_or(Vec2::ZERO, |o| o - rect.min);
        }
        if r.dragged() && let Some(m) = ui.input(|i| i.pointer.latest_pos()) {
            let t = ((m - self.pet_grab - area.min) / free).clamp(Vec2::ZERO, Vec2::splat(1.0));
            cfg.pet_pos = [t.x, t.y];
        }
        let p = ui.painter().with_clip_rect(screen.intersect(ui.clip_rect()));
        let at = rect.translate(Vec2::from(step.shake) * 3.0 * zoom);
        p.image(texture.id(), at, FULL, Color32::WHITE);
        let hot = ui.ctx().animate_bool_with_time(id.with("hot"), r.hovered() || r.dragged(), 0.15);
        p.rect_stroke(rect.expand(2.0), 3.0, (1.5, ICE.gamma_multiply(0.45 + 0.55 * hot)), StrokeKind::Outside);
        r.on_hover_cursor(CursorIcon::Grab);
    }

    fn pet(&mut self, ui: &mut Ui, cfg: &mut Config, shared: &Arc<Shared>, step: Option<&Step>) {
        if let Some(path) = ui.input(|i| i.raw.dropped_files.first().map(|f| f.path().to_path_buf())) {
            pet::choose(shared, Some(path));
        }
        let (busy, error) = {
            let st = shared.pet.lock().unwrap();
            (st.busy, st.error)
        };
        ui.horizontal(|ui| {
            ui.label(heading("Tu animación", 16.0));
            if step.is_some() {
                ui.add_space(8.0);
                ui.checkbox(&mut cfg.pet, "Mostrar en el overlay");
            }
        });
        let text = "Un GIF, PNG animado o WebP con fondo transparente acompaña al overlay: va tranquilo con el PC en reposo y se agita cuando está casi a tope.";
        ui.add(egui::Label::new(RichText::new(text).color(theme::muted())).wrap());
        ui.add_space(4.0);
        ui.horizontal_top(|ui| {
            if let (Some(step), Some((a, _, texture))) = (step, &self.shown) {
                let (rect, _) = ui.allocate_exact_size(vec2(150.0, 150.0), Sense::hover());
                let p = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                scene(&p, rect, 0.35);
                let size = Vec2::from(a.fit(118.0));
                let at = Rect::from_center_size(rect.center() + Vec2::from(step.shake) * 3.0, size);
                p.image(texture.id(), at, FULL, Color32::WHITE);
                ui.add_space(10.0);
            }
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    let text = match (busy, step) {
                        (true, _) => "Abriendo…",
                        (_, None) => "Elegir animación",
                        _ => "Cambiar",
                    };
                    if ui.add_enabled(!busy, egui::Button::new(text)).clicked() {
                        pet::choose(shared, None);
                    }
                    if step.is_some() && ui.add_enabled(!busy, egui::Button::new("Quitar")).clicked() {
                        pet::forget(shared);
                        cfg.pet = false;
                    }
                    ui.label(RichText::new("También puedes soltar el archivo aquí.").color(theme::muted()));
                });
                if let Some(e) = error {
                    ui.label(RichText::new(e).color(theme::readable(DANGER)));
                }
                if step.is_none() {
                    return;
                }
                let name = |ui: &mut Ui, t: &str| {
                    ui.allocate_ui_with_layout(vec2(96.0, 26.0), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        ui.set_min_size(vec2(96.0, 26.0));
                        ui.label(t);
                    });
                };
                ui.horizontal(|ui| {
                    name(ui, "Tamaño");
                    ui.spacing_mut().slider_width = 200.0;
                    ui.add(egui::Slider::new(&mut cfg.pet_size, pet::SIZES).step_by(5.0).fixed_decimals(0).suffix(" px"));
                });
                ui.horizontal(|ui| {
                    name(ui, "Sigue a");
                    for (f, n) in Follow::ALL {
                        ui.selectable_value(&mut cfg.pet_follow, f, n);
                    }
                });
                ui.horizontal(|ui| {
                    name(ui, "Vista previa");
                    for (v, n) in [(None, "En vivo"), (Some(0.0), "En reposo"), (Some(0.5), "Normal"), (Some(1.0), "A tope")] {
                        ui.selectable_value(&mut self.pretend, v, n);
                    }
                });
            });
        });
    }

    /// Miniatura del monitor con el overlay a su tamaño y en su sitio reales.
    fn screen(&mut self, ui: &mut Ui, cfg: &mut Config, now: &Sample) {
        let monitor = ui.input(|i| i.viewport().monitor_size).filter(|m| m.x > 100.0 && m.y > 100.0);
        let monitor = monitor.unwrap_or(vec2(1920.0, 1080.0));
        let size = vec2(ui.available_width(), 250.0);
        let zoom = (size.x / monitor.x).min(size.y / monitor.y);
        let (screen, back) = ui.allocate_exact_size(monitor * zoom, Sense::click());
        let p = ui.painter().with_clip_rect(screen.intersect(ui.clip_rect()));
        scene(&p, screen, 0.0);

        self.screen = Some((screen, zoom));
        let k = cfg.scale * zoom;
        // Se reparte a tamaño real y se reduce, para redondear igual que el overlay.
        let block = block(ui, cfg, now, cfg.scale);
        let area = screen.shrink(layout::MARGIN * k);
        let block_size = vec2(block.w, block.h) * zoom;
        let free = (area.size() - block_size).max(Vec2::ZERO);
        let rect = Rect::from_min_size(area.min + free * Vec2::from(cfg.pos), block_size);

        let id = Id::unique("overlay-position");
        let r = ui.interact(rect.expand(4.0).intersect(screen), id, Sense::click_and_drag());
        r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Mover el overlay"));
        let pointer = ui.input(|i| i.pointer.latest_pos());
        // Se pega a los bordes y al centro cuando está cerca.
        let snap = |min: Pos2| {
            let at = |v: f32, free: f32| {
                let t = if free > 0.0 { (v / free).clamp(0.0, 1.0) } else { 0.0 };
                [0.0, 0.5, 1.0].into_iter().find(|a| (t - a).abs() * free < 8.0).unwrap_or(t)
            };
            [at(min.x - area.left(), free.x), at(min.y - area.top(), free.y)]
        };
        if r.drag_started() {
            self.remember(cfg);
            self.grab = ui.input(|i| i.pointer.press_origin()).map_or(Vec2::ZERO, |o| o - rect.min);
        }
        if r.dragged() && let Some(m) = pointer {
            cfg.pos = snap(m - self.grab);
        } else if back.clicked() && let Some(m) = back.interact_pointer_pos() {
            self.remember(cfg);
            cfg.pos = snap(m - block_size / 2.0);
        }
        if r.clicked() {
            r.request_focus();
        }
        if r.has_focus() {
            let arrows = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
            ui.memory_mut(|m| m.set_focus_lock_filter(id, arrows));
            let step = ui.input(|i| {
                let n = |k| i.num_presses(k) as f32;
                vec2(n(Key::ArrowRight) - n(Key::ArrowLeft), n(Key::ArrowDown) - n(Key::ArrowUp))
            });
            if step != Vec2::ZERO {
                self.remember(cfg);
                cfg.pos = [(cfg.pos[0] + step.x * 0.01).clamp(0.0, 1.0), (cfg.pos[1] + step.y * 0.01).clamp(0.0, 1.0)];
            }
        }

        // Suaviza el salto de un clic, pero al arrastrar va pegado al ratón.
        let time = if r.dragged() { 0.0 } else { 0.16 };
        let x = ui.ctx().animate_value_with_time(id.with("x"), cfg.pos[0], time);
        let y = ui.ctx().animate_value_with_time(id.with("y"), cfg.pos[1], time);
        let rect = Rect::from_min_size(area.min + free * vec2(x, y), block_size);
        if r.dragged() {
            let guide = Stroke::new(1.0, ICE);
            for (t, x) in [(0.0, area.left()), (0.5, screen.center().x), (1.0, area.right())] {
                if cfg.pos[0] == t {
                    p.vline(x, screen.y_range(), guide);
                }
            }
            for (t, y) in [(0.0, area.top()), (0.5, screen.center().y), (1.0, area.bottom())] {
                if cfg.pos[1] == t {
                    p.hline(screen.x_range(), y, guide);
                }
            }
        }
        paint_back(&p, rect, cfg.opacity);
        for c in &block.cells {
            let y = rect.top() + (block.top + (c.row as f32 + 0.5) * block.line) * zoom;
            let (x, align) = anchor(c);
            p.text(pos2(rect.left() + x * zoom, y), align, &c.text, theme::title(layout::FONT * k), rgb(c.color));
        }
        let hot = ui.ctx().animate_bool_with_time(id.with("hot"), r.hovered() || r.dragged() || r.has_focus(), 0.15);
        p.rect_stroke(rect.expand(3.0), 3.0, (1.5, ICE.gamma_multiply(0.45 + 0.55 * hot)), StrokeKind::Outside);
        // Tapa las esquinas rectas del paisaje.
        ui.painter().rect_stroke(screen, 6.0, (3.0, theme::surface()), StrokeKind::Outside);
        ui.painter().rect_stroke(screen, 6.0, (1.0, theme::grid()), StrokeKind::Outside);
        if r.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        } else {
            r.on_hover_cursor(CursorIcon::Grab);
        }
    }

    fn data(&mut self, ui: &mut Ui, cfg: &mut Config, now: &Sample) {
        ui.horizontal(|ui| {
            ui.label(heading("Datos", 16.0));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let undo = ui.add_enabled(!self.undo.is_empty(), egui::Button::new("Deshacer")).on_hover_text("Ctrl+Z");
                let key = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Key::Z));
                if (undo.clicked() || key) && self.drag.is_none() && let Some((rows, pos)) = self.undo.pop() {
                    (cfg.rows, cfg.pos) = (rows, pos);
                }
                ui.add_space(8.0);
                for (i, (name, _)) in layout::PRESETS.iter().enumerate().rev() {
                    let rows = layout::preset(i);
                    if ui.add(egui::Button::new(*name).selected(cfg.rows == rows)).clicked() {
                        self.set_rows(cfg, rows);
                    }
                }
                ui.label(RichText::new("Diseños listos").color(theme::muted()));
            });
        });
        ui.label(
            RichText::new(
                "Arrastra cada dato a su sitio. Con la etiqueta de color mueves todo el grupo; si lo sueltas fuera, se quita.",
            )
            .color(theme::muted()),
        );

        let removing = self.canvas(ui, cfg, now);

        for groups in [&["FPS", "CPU"][..], &["GPU", "VRAM"], &["RAM", "HORA"]] {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 7.0;
                for g in groups {
                    let mut items = Item::ALL.into_iter().filter(|i| i.group() == *g).peekable();
                    let color = items.peek().map_or(theme::ink(), |i| theme::readable(rgb(i.color())));
                    let (label, _) = ui.allocate_exact_size(vec2(42.0, 30.0), Sense::hover());
                    ui.painter().text(label.left_center(), Align2::LEFT_CENTER, g, theme::title(13.5), color);
                    for item in items {
                        let on = cfg.rows.iter().flatten().any(|i| *i == item);
                        let r = chip(ui, item, on);
                        if r.drag_started() {
                            self.drag = Some(Drag { items: vec![item], from_block: false });
                        } else if r.clicked() {
                            let to = (!on).then(|| layout::natural(&cfg.rows, item));
                            let rows = layout::place(&cfg.rows, &[item], to);
                            self.set_rows(cfg, rows);
                        }
                    }
                    ui.add_space(14.0);
                }
            });
        }
        self.ghost(ui, now, removing);
    }

    /// El overlay ampliado. Devuelve si soltar ahora quitaría lo que se arrastra.
    fn canvas(&mut self, ui: &mut Ui, cfg: &mut Config, now: &Sample) -> bool {
        let width = ui.available_width();
        let natural = block(ui, cfg, now, 1.0);
        let k = (1.35f32).min((width - 40.0) / natural.w);
        let block = block(ui, cfg, now, k);
        let (canvas, _) = ui.allocate_exact_size(vec2(width, (block.h + 36.0).max(150.0)), Sense::hover());
        let p = ui.painter().with_clip_rect(canvas.intersect(ui.clip_rect()));
        scene(&p, canvas, 0.55);
        let empty = block.cells.is_empty();
        let size = if empty { vec2(300.0, 60.0) } else { vec2(block.w, block.h) };
        let rect = Rect::from_center_size(canvas.center(), size);
        let rect = Rect::from_min_size(rect.min.round(), size);
        paint_back(&p, rect, cfg.opacity);
        if empty {
            p.rect_stroke(rect, 6.0, (1.0, MUTED), StrokeKind::Inside);
            p.text(rect.center(), Align2::CENTER_CENTER, "Arrastra aquí un dato", FontId::proportional(14.0), INK);
        }

        let row_top = |row: usize| rect.top() + block.top + row as f32 * block.line;
        for c in &block.cells {
            let slot = Rect::from_min_size(pos2(rect.left() + c.x, row_top(c.row)), vec2(c.w, block.line));
            let id = Id::unique(("cell", c.item, c.label));
            let r = ui.interact(slot.expand2(vec2(5.0, 0.0)), id, Sense::click_and_drag());
            let name = format!("{} {}", c.item.group(), if c.label { "(grupo)" } else { c.item.name() });
            r.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
            if r.drag_started() {
                let items = if c.label {
                    let same = |i: &&Item| i.group() == c.item.group();
                    cfg.rows[c.row][c.index..].iter().take_while(same).copied().collect()
                } else {
                    vec![c.item]
                };
                self.drag = Some(Drag { items, from_block: true });
            }
            let moving = self.drag.as_ref().is_some_and(|d| d.items.contains(&c.item) && (!c.label || d.items.len() > 1));
            let hot = ui.ctx().animate_bool_with_time(id.with("hot"), r.hovered() && self.drag.is_none(), 0.12);
            // Al reordenar, cada dato se desliza hasta su nuevo sitio.
            let (x, align) = anchor(c);
            let x = ui.ctx().animate_value_with_time(id.with("x"), x, 0.16);
            let y = ui.ctx().animate_value_with_time(id.with("y"), (c.row as f32 + 0.5) * block.line, 0.16);
            p.rect_filled(slot.expand2(vec2(5.0, -2.0)), 5.0, ACCENT.gamma_multiply(0.6 * hot));
            let color = rgb(c.color).gamma_multiply(if moving { 0.3 } else { 1.0 });
            let at = pos2(rect.left() + x, rect.top() + block.top + y);
            p.text(at, align, &c.text, theme::title(layout::FONT * k), color);
            let r = r.on_hover_cursor(CursorIcon::Grab);
            if self.drag.is_none() {
                let note = match c.item {
                    _ if c.label => "Arrastra para mover el grupo".to_string(),
                    Item::Fps | Item::FrameTime | Item::Played => format!("{name}: solo aparece dentro de un juego"),
                    _ => name,
                };
                r.on_hover_text(note);
            }
        }

        let Some(drag) = &self.drag else { return false };
        let pointer = ui.input(|i| i.pointer.latest_pos());
        // Fuera de la zona visible (al desplazar la página) no cuenta como destino.
        let zone = rect.expand2(vec2(40.0, 24.0)).intersect(p.clip_rect());
        let target = pointer.filter(|m| zone.contains(*m)).map(|m| drop_target(&block, &cfg.rows, m - rect.min));
        if let Some(t) = target {
            p.rect_stroke(rect.expand(3.0), 4.0, (1.0, ICE.gamma_multiply(0.6)), StrokeKind::Outside);
            let line = Stroke::new(3.0, ICE);
            match t {
                Target::NewRow(r) if !empty => {
                    p.hline(rect.x_range(), row_top(r), line);
                }
                Target::In(row, i) => {
                    let mut cells = block.cells.iter().filter(|c| c.row == row);
                    let x = match cells.clone().find(|c| c.index == i) {
                        Some(c) => c.x - 6.0 * k,
                        None => cells.next_back().map_or(0.0, |c| c.x + c.w + 4.0 * k),
                    };
                    p.vline(rect.left() + x, row_top(row) + 2.0..=row_top(row) + block.line - 2.0, line);
                }
                _ => {}
            }
        }
        let removing = target.is_none() && drag.from_block;
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.drag = None;
        } else if !ui.input(|i| i.pointer.primary_down()) {
            // Si el ratón salió de la ventana no se sabe dónde se soltó: no se toca nada.
            if pointer.is_some() && (target.is_some() || removing) {
                let rows = layout::place(&cfg.rows, &drag.items, target);
                self.set_rows(cfg, rows);
            }
            self.drag = None;
        }
        removing && self.drag.is_some()
    }

    /// Lo que se está arrastrando, junto al ratón.
    fn ghost(&self, ui: &Ui, now: &Sample, removing: bool) {
        let (Some(d), Some(m)) = (&self.drag, ui.input(|i| i.pointer.latest_pos())) else { return };
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let values: Vec<_> = d.items.iter().map(|i| i.sample_value(now).0).collect();
        let mut text = format!("{}  {}", d.items[0].group(), values.join("  "));
        if removing {
            text += "   ·  Suelta para quitar";
        }
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("ghost")));
        let galley = p.layout_no_wrap(text, theme::title(14.5), INK);
        let screen = ui.ctx().content_rect();
        let x = (m.x + 14.0).min(screen.right() - galley.size().x - 24.0);
        let y = (m.y + 12.0).min(screen.bottom() - 40.0);
        let rect = Rect::from_min_size(pos2(x, y), galley.size() + vec2(20.0, 12.0));
        p.rect_filled(rect, 8.0, PAGE.gamma_multiply(0.95));
        p.rect_stroke(rect, 8.0, (1.5, if removing { DANGER } else { ICE }), StrokeKind::Inside);
        p.galley(rect.min + vec2(10.0, 6.0), galley, INK);
    }
}

fn options(ui: &mut Ui, cfg: &mut Config, shared: &Shared) {
    ui.label(heading("Cómo se ve", 16.0));
    ui.checkbox(&mut cfg.overlay_enabled, "Activar overlay (Ctrl+Shift+F10)");
    if shared.hotkey_failed.load(Ordering::Relaxed) {
        ui.label("Otro programa ya usa Ctrl+Shift+F10; activa el overlay desde aquí.");
    }
    ui.radio_value(&mut cfg.only_fullscreen, true, "Solo en juegos a pantalla completa");
    ui.radio_value(&mut cfg.only_fullscreen, false, "Siempre visible");
    ui.add_space(4.0);
    ui.spacing_mut().slider_width = 200.0;
    ui.label("Tamaño");
    ui.add(egui::Slider::new(&mut cfg.scale, 0.7..=2.5).step_by(0.1).fixed_decimals(1).suffix("×"));
    ui.label("Opacidad del fondo");
    let percent = |v: f64, _| format!("{:.0} %", v * 100.0);
    let parse = |s: &str| s.trim_end_matches(['%', ' ']).parse::<f64>().ok().map(|v| v / 100.0);
    ui.add(egui::Slider::new(&mut cfg.opacity, 0.0..=1.0).step_by(0.05).custom_formatter(percent).custom_parser(parse));
    ui.add_space(6.0);
    let mut until = shared.test_until.lock().unwrap();
    let left = until.map_or(Duration::ZERO, |t| t.saturating_duration_since(Instant::now()));
    let text = if left.is_zero() {
        "Ver en mi pantalla".to_string()
    } else {
        ui.ctx().request_repaint_after(Duration::from_millis(200));
        format!("Se ve en tu pantalla · {} s", left.as_secs() + 1)
    };
    if theme::primary(ui, &text, 230.0).clicked() {
        *until = Some(Instant::now() + TEST);
    }
}

fn block(ui: &Ui, cfg: &Config, now: &Sample, k: f32) -> Block {
    let font = theme::title(layout::FONT * k);
    let measure = |t: &str| ui.painter().layout_no_wrap(t.into(), font.clone(), INK).size().x;
    layout::arrange(&cfg.rows, |i| Some(i.sample_value(now)), measure, k)
}

/// Punto de apoyo horizontal de un texto dentro del bloque.
fn anchor(c: &layout::Cell) -> (f32, Align2) {
    if c.align_right { (c.x + c.w, Align2::RIGHT_CENTER) } else { (c.x, Align2::LEFT_CENTER) }
}

/// Entre dos filas se crea una nueva; sobre una fila, entra entre sus datos.
fn drop_target(b: &Block, rows: &Rows, at: Vec2) -> Target {
    let y = (at.y - b.top) / b.line;
    let near = y.round();
    if y < 0.0 || y >= rows.len() as f32 || (y - near).abs() < 0.24 {
        return Target::NewRow(near.clamp(0.0, rows.len() as f32) as usize);
    }
    let row = y as usize;
    let before = b.cells.iter().filter(|c| c.row == row && !c.label && c.x + c.w / 2.0 < at.x);
    Target::In(row, before.count())
}

fn chip(ui: &mut Ui, item: Item, on: bool) -> Response {
    let galley = ui.painter().layout_no_wrap(item.name().into(), FontId::proportional(13.5), Color32::PLACEHOLDER);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 40.0, 30.0), Sense::hover());
    let r = ui.interact(rect, Id::unique(("chip", item)), Sense::click_and_drag());
    let name = format!("{} {}", item.group(), item.name());
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, on, &name));
    let hot = ui.ctx().animate_bool_with_time(r.id.with("hot"), r.hovered() || r.has_focus(), 0.12);
    let t = ui.ctx().animate_bool_with_time(r.id.with("on"), on, 0.16);
    // Encendido va sobre azul, así que el texto es blanco en los dos modos.
    let front = theme::ink().lerp_to_gamma(INK, t);
    let p = ui.painter();
    let strength = if theme::light() { 1.0 } else { 0.75 };
    p.rect_filled(rect, 15.0, theme::page().lerp_to_gamma(ACCENT, t * strength).lerp_to_gamma(ICE, hot * 0.12));
    p.rect_stroke(rect, 15.0, (1.0, theme::grid().lerp_to_gamma(ICE, (t * 0.4 + hot * 0.6).min(1.0))), StrokeKind::Inside);
    let c = rect.left_center() + vec2(17.0, 0.0);
    let line = Stroke::new(1.8, if on { front } else { theme::muted() });
    if on {
        p.line(vec![c + vec2(-4.5, 0.0), c + vec2(-1.5, 3.5), c + vec2(4.5, -3.5)], line);
    } else {
        p.hline(c.x - 4.5..=c.x + 4.5, c.y, line);
        p.vline(c.x, c.y - 4.5..=c.y + 4.5, line);
    }
    p.galley(pos2(rect.left() + 28.0, rect.center().y - galley.size().y / 2.0), galley, front);
    let r = r.on_hover_cursor(CursorIcon::PointingHand);
    if r.dragged() { r } else { r.on_hover_text(if on { "Clic para quitarlo" } else { "Clic para añadirlo, o arrástralo" }) }
}

fn paint_back(p: &Painter, rect: Rect, opacity: f32) {
    p.rect_filled(rect, 0.0, Color32::from_black_alpha((opacity * 255.0) as u8));
}

/// Paisaje helado que hace de juego, para juzgar la opacidad. `dim` lo oscurece.
fn scene(p: &Painter, r: Rect, dim: f32) {
    let shade = |c: u32| {
        Color32::from_rgb((c >> 16) as u8, (c >> 8) as u8, c as u8).lerp_to_gamma(PAGE, dim)
    };
    let at = |x: f32, y: f32| r.min + r.size() * vec2(x, y);
    let mut sky = egui::Mesh::default();
    for (y, c) in [(0.0, 0x17_3B_66), (1.0, 0x8F_C4_DE)] {
        sky.colored_vertex(at(0.0, y), shade(c));
        sky.colored_vertex(at(1.0, y), shade(c));
    }
    sky.add_triangle(0, 1, 2);
    sky.add_triangle(1, 2, 3);
    p.add(sky);
    let hill = |a: (f32, f32), top: (f32, f32), b: (f32, f32), light: u32, dark: u32| {
        let foot = at(top.0 + (b.0 - a.0) * 0.08, 1.0);
        for (side, c) in [(a, light), (b, dark)] {
            let points = vec![at(top.0, top.1), foot, at(side.0, side.1)];
            p.add(egui::Shape::convex_polygon(points, shade(c), Stroke::NONE));
        }
    };
    hill((-0.1, 1.0), (0.2, 0.42), (0.52, 1.0), 0x5B_92_B8, 0x3D_70_99);
    hill((0.5, 1.0), (0.84, 0.36), (1.15, 1.0), 0x5B_92_B8, 0x3D_70_99);
    hill((0.18, 1.0), (0.53, 0.55), (0.9, 1.0), 0x2F_5F_88, 0x1F_47_6D);
}

#[cfg(test)]
mod tests {
    use super::*;
    use Item::*;

    struct Bench {
        ctx: egui::Context,
        editor: Editor,
        cfg: Config,
        shared: Arc<Shared>,
        time: f64,
    }

    impl Bench {
        fn new() -> Self {
            let ctx = egui::Context::default();
            theme::apply(&ctx);
            let mut b = Bench { ctx, editor: Editor::default(), cfg: Config::default(), shared: Arc::new(Shared::default()), time: 0.0 };
            b.frame(vec![]);
            b.frame(vec![]);
            b
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            self.time += 0.3;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(976.0, 1100.0))),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let Self { ctx, editor, cfg, shared, .. } = self;
            ctx.run_ui(input, |ui| editor.show(ui, cfg, shared)).textures_delta.clear();
        }

        fn button(&mut self, pos: Pos2, pressed: bool) {
            let button = egui::PointerButton::Primary;
            self.frame(vec![egui::Event::PointerButton { pos, button, pressed, modifiers: Default::default() }]);
        }

        fn hold(&mut self, from: Pos2, to: Pos2) {
            self.frame(vec![egui::Event::PointerMoved(from)]);
            self.button(from, true);
            for t in [0.3, 0.7, 1.0, 1.0] {
                self.frame(vec![egui::Event::PointerMoved(from + (to - from) * t)]);
            }
        }

        fn drag(&mut self, from: Pos2, to: Pos2) {
            self.hold(from, to);
            self.button(to, false);
            self.frame(vec![]);
        }

        fn key(&mut self, key: Key, modifiers: egui::Modifiers) {
            self.frame(vec![egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers }]);
        }

        fn rect(&mut self, id: Id) -> Rect {
            // egui responde con las posiciones del cuadro anterior.
            self.frame(vec![]);
            self.frame(vec![]);
            self.ctx.read_response(id).unwrap().rect
        }

        fn cell(&mut self, i: Item) -> Rect {
            self.rect(Id::unique(("cell", i, false)))
        }
    }

    #[test]
    fn dragging_data() {
        let mut b = Bench::new();
        // Entre datos de otra fila.
        let (from, to) = (b.cell(CpuTemp).center(), b.cell(CpuUsage).left_center() + vec2(2.0, 0.0));
        b.drag(from, to);
        assert_eq!(b.cfg.rows[1], [CpuTemp, CpuUsage, CpuPower, CpuClock]);
        let (from, to) = (b.cell(GpuTemp).center(), b.cell(CpuClock).right_center() - vec2(2.0, 0.0));
        b.drag(from, to);
        assert_eq!(b.cfg.rows[1], [CpuTemp, CpuUsage, CpuPower, CpuClock, GpuTemp]);
        // La etiqueta lleva el grupo entero a una fila nueva al final.
        let label = b.rect(Id::unique(("cell", CpuTemp, true)));
        let to = b.cell(Clock).center_bottom() + vec2(0.0, 6.0);
        b.drag(label.center(), to);
        assert_eq!(b.cfg.rows.last().unwrap(), &[CpuTemp, CpuUsage, CpuPower, CpuClock]);
        assert_eq!(b.cfg.rows[1], [GpuTemp]);
        // Fuera del overlay se quita; Ctrl+Z lo recupera.
        let before = b.cfg.rows.clone();
        let (from, to) = (b.cell(Fps).center(), b.cell(Fps).center() - vec2(400.0, 0.0));
        b.drag(from, to);
        assert!(!b.cfg.rows.iter().flatten().any(|i| *i == Fps));
        b.key(Key::Z, egui::Modifiers::COMMAND);
        assert_eq!(b.cfg.rows, before);
        // Escape cancela.
        let (from, to) = (b.cell(Fps).center(), b.cell(Fps).center() - vec2(400.0, 0.0));
        b.hold(from, to);
        b.key(Key::Escape, Default::default());
        b.button(pos2(5.0, 5.0), false);
        assert_eq!(b.cfg.rows, before);
    }

    #[test]
    fn empty_overlay_accepts_data() {
        let mut b = Bench::new();
        b.cfg.rows = vec![vec![Fps]];
        b.frame(vec![]);
        let at = b.cell(Fps).center();
        b.drag(at, at - vec2(400.0, 0.0));
        assert!(b.cfg.rows.is_empty());
        let chip = |i| Id::unique(("chip", i));
        let (from, to) = (b.rect(chip(RamTemp)).center(), at);
        b.drag(from, to);
        assert_eq!(b.cfg.rows, [[RamTemp]]);
        // Un clic lo añade junto a su grupo; otro lo quita.
        for rows in [vec![vec![RamUsage, RamTemp]], vec![vec![RamTemp]]] {
            let at = b.rect(chip(RamUsage)).center();
            b.frame(vec![egui::Event::PointerMoved(at)]);
            b.button(at, true);
            b.button(at, false);
            b.frame(vec![]);
            assert_eq!(b.cfg.rows, rows);
        }
    }

    #[test]
    fn dragging_the_animation() {
        let mut b = Bench::new();
        let gif = {
            use image::{Delay, Frame, Rgba, RgbaImage};
            let mut out = vec![];
            let mut e = image::codecs::gif::GifEncoder::new(&mut out);
            for c in [0, 255] {
                let img = RgbaImage::from_pixel(8, 8, Rgba([c, 0, 0, 255]));
                e.encode_frame(Frame::from_parts(img, 0, 0, Delay::from_numer_denom_ms(50, 1))).unwrap();
            }
            drop(e);
            out
        };
        b.shared.pet.lock().unwrap().animation = pet::decode(&gif).ok().map(Arc::new);
        b.cfg.pet = true;
        let id = Id::unique("pet-position");
        let start = b.rect(id).center();
        b.drag(start, start - vec2(150.0, 90.0));
        let [x, y] = b.cfg.pet_pos;
        assert!(x > 0.1 && x < 0.9 && y > 0.1 && y < 0.9, "{x} {y}");
        // El overlay no se mueve con ella.
        assert_eq!(b.cfg.pos, [0.0, 0.0]);
        let from = b.rect(id).center();
        b.drag(from, pos2(-5000.0, -5000.0));
        assert_eq!(b.cfg.pet_pos, [0.0, 0.0]);
    }

    #[test]
    fn dragging_position() {
        let mut b = Bench::new();
        let id = Id::unique("overlay-position");
        let start = b.rect(id).center();
        b.drag(start, start + vec2(150.0, 90.0));
        let [x, y] = b.cfg.pos;
        assert!(x > 0.1 && x < 0.9 && y > 0.1 && y < 0.9, "{x} {y}");
        // Más allá del borde se queda en la esquina.
        let (from, to) = (b.rect(id).center(), pos2(5000.0, 5000.0));
        b.drag(from, to);
        assert_eq!(b.cfg.pos, [1.0, 1.0]);
        let (from, to) = (b.rect(id).center(), start + vec2(3.0, 3.0));
        b.drag(from, to);
        assert_eq!(b.cfg.pos, [0.0, 0.0]);
        assert_eq!(b.editor.undo.len(), 3);
        // Con el teclado, tras hacerle clic.
        let at = b.rect(id).center();
        b.button(at, true);
        b.button(at, false);
        b.frame(vec![]);
        b.key(Key::ArrowRight, Default::default());
        assert!((b.cfg.pos[0] - 0.01).abs() < 1e-6);
    }
}

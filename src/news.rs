//! Ventana breve con las novedades, que sale una vez después de actualizar.

use crate::theme::{self, heading};
use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, ScrollArea, Ui, vec2};

/// El mismo texto que se publica con cada versión.
const NOTES: &str = include_str!("../NOVEDADES.md");

struct Notes {
    intro: String,
    /// (título, explicación)
    items: Vec<(String, String)>,
}

/// En la lista el texto sigue a los dos puntos; aquí va en su propia línea.
fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map_or(String::new(), |f| f.to_uppercase().chain(c).collect())
}

fn parse(text: &str) -> Notes {
    let mut notes = Notes { intro: String::new(), items: vec![] };
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
        match line.strip_prefix("- ") {
            Some(item) => notes.items.push(match item.strip_prefix("**").and_then(|i| i.split_once("**")) {
                Some((title, rest)) => (title.trim_end_matches(':').into(), capital(rest.trim())),
                None => (item.into(), String::new()),
            }),
            None => notes.intro = line.into(),
        }
    }
    notes
}

/// Devuelve true cuando se cierra.
pub fn show(ui: &mut Ui, logo: &egui::TextureHandle) -> bool {
    let notes = parse(NOTES);
    let frame = egui::Frame::new()
        .fill(theme::surface())
        .stroke((1.0, theme::grid()))
        .corner_radius(CornerRadius::same(14))
        .inner_margin(Margin::same(26));
    let height = ui.ctx().content_rect().height();
    let modal = egui::Modal::new(egui::Id::unique("news"))
        .frame(frame)
        .backdrop_color(Color32::from_black_alpha(if theme::light() { 90 } else { 150 }));
    let r = modal.show(ui.ctx(), |ui| {
        ui.set_width(460.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 14.0;
            ui.add(egui::Image::new(logo).fit_to_exact_size(vec2(46.0, 46.0)));
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.label(heading(format!("Novedades de la versión {}", crate::update::CURRENT), 21.0));
                ui.label(RichText::new(&notes.intro).color(theme::muted()));
            });
        });
        ui.add_space(12.0);
        ScrollArea::vertical().max_height((height - 240.0).max(80.0)).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 3.0;
            for (title, text) in &notes.items {
                ui.label(heading(title, 15.0));
                if !text.is_empty() {
                    ui.add(egui::Label::new(RichText::new(text).color(theme::muted())).wrap());
                }
                ui.add_space(11.0);
            }
        });
        ui.add_space(4.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
            theme::primary(ui, "Entendido", 130.0).clicked()
        }).inner
    });
    r.inner || r.should_close()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_of_this_version() {
        assert_eq!(NOTES.lines().next(), Some(format!("## Drimitor {}", crate::update::CURRENT).as_str()));
        let n = parse(NOTES);
        assert!(!n.intro.is_empty() && !n.items.is_empty());
        // Nada de formato a medio interpretar.
        assert!(n.items.iter().all(|(a, b)| !a.contains('*') && !b.contains('*') && !b.is_empty()));
    }
}

//! Qué datos muestra el overlay y cómo se reparten. Lo usan por igual el overlay
//! real y la vista previa, para que lo que se edita sea lo que se ve en el juego.

use crate::level;
use crate::sensors::Sample;
use serde::{Deserialize, Serialize};

pub type Rgb = [u8; 3];
pub const INK: Rgb = [0xEF, 0xEF, 0xEF];
/// Tamaño de letra, margen con el borde de la pantalla y alto de fila, a escala 1.
pub const FONT: f32 = 15.0;
pub const MARGIN: f32 = 12.0;
const LINE: f32 = 21.0;
const PAD: f32 = 9.0;
const GAP: f32 = 12.0;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Serialize, Deserialize)]
pub enum Item {
    Fps,
    FrameTime,
    CpuUsage,
    CpuTemp,
    CpuPower,
    CpuClock,
    GpuUsage,
    GpuTemp,
    GpuPower,
    GpuClock,
    VramUsage,
    VramUsed,
    RamUsage,
    RamTemp,
    RamUsed,
    Clock,
    Played,
}
use Item::*;

pub type Rows = Vec<Vec<Item>>;

impl Item {
    pub const ALL: [Item; 17] = [
        Fps, FrameTime, CpuUsage, CpuTemp, CpuPower, CpuClock, GpuUsage, GpuTemp, GpuPower, GpuClock,
        VramUsage, VramUsed, RamUsage, RamTemp, RamUsed, Clock, Played,
    ];

    /// Etiqueta que antecede al dato en el overlay.
    pub fn group(self) -> &'static str {
        match self {
            Fps | FrameTime => "FPS",
            CpuUsage | CpuTemp | CpuPower | CpuClock => "CPU",
            GpuUsage | GpuTemp | GpuPower | GpuClock => "GPU",
            VramUsage | VramUsed => "VRAM",
            RamUsage | RamTemp | RamUsed => "RAM",
            Clock | Played => "HORA",
        }
    }

    pub fn color(self) -> Rgb {
        match self.group() {
            "CPU" => crate::CPU_COLOR,
            "GPU" | "VRAM" => crate::GPU_COLOR,
            "RAM" => crate::RAM_COLOR,
            _ => INK,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Fps => "Fotogramas",
            FrameTime => "Milisegundos",
            CpuUsage | GpuUsage | VramUsage | RamUsage => "Uso",
            CpuTemp | GpuTemp | RamTemp => "Temperatura",
            CpuPower | GpuPower => "Consumo",
            CpuClock | GpuClock => "Frecuencia",
            VramUsed | RamUsed => "Gigas en uso",
            Clock => "Hora actual",
            Played => "Tiempo de juego",
        }
    }

    /// Texto más ancho posible: cada dato reserva su sitio para que los números no bailen.
    fn widest(self) -> &'static str {
        match self {
            Fps => "888",
            FrameTime => "88.8 ms",
            CpuUsage | GpuUsage | VramUsage | RamUsage => "100%",
            CpuTemp | GpuTemp | RamTemp => "100°C",
            CpuPower | GpuPower => "888 W",
            CpuClock | GpuClock => "8.8 GHz",
            VramUsed | RamUsed => "88.8 / 88.8 GB",
            Clock => "88:88",
            Played => "88 h 88 min",
        }
    }

    /// Los datos largos, al final de su fila, se alinean al borde derecho sin
    /// ensanchar la columna de los demás.
    fn floats(self) -> bool {
        matches!(self, FrameTime | VramUsed | RamUsed | Played)
    }

    /// `None` si ahora no hay nada que mostrar (FPS sin juego, VRAM sin GPU…).
    pub fn value(self, s: &Sample) -> Option<(String, Rgb)> {
        let g = &s.gpu;
        let n = |v: Option<f64>, unit: &str| {
            Some((v.map_or(format!("–{unit}"), |v| format!("{v:.0}{unit}")), INK))
        };
        let ghz = |v: Option<f64>| {
            Some((v.map_or("– GHz".into(), |v| format!("{:.1} GHz", v / 1000.0)), INK))
        };
        let temp = |v: Option<f64>, limits| {
            let color = v.and_then(|v| level(v, limits)).map_or(INK, |l| l.color);
            n(v, "°C").map(|t| (t.0, color))
        };
        let gb = |used: f64, total: f64| Some((format!("{used:.1} / {total:.1} GB"), INK));
        match self {
            Fps => s.fps.and_then(|f| n(Some(f), "")),
            FrameTime => s.fps.filter(|f| *f > 0.0).map(|f| (format!("{:.1} ms", 1000.0 / f), INK)),
            CpuUsage => n(s.cpu_usage, "%"),
            CpuTemp => temp(s.cpu_temp, crate::CPU_LIMITS),
            CpuPower => n(s.cpu_power, " W"),
            CpuClock => ghz(s.cpu_mhz),
            GpuUsage => n(g.usage, "%"),
            GpuTemp => temp(g.temp, crate::GPU_LIMITS),
            GpuPower => n(g.power, " W"),
            GpuClock => ghz(g.core_mhz),
            VramUsage => n(Some(g.vram_used? / g.vram_total? * 100.0), "%"),
            VramUsed => gb(g.vram_used?, g.vram_total?),
            RamUsage if s.ram_total > 0.0 => n(Some(s.ram_used / s.ram_total * 100.0), "%"),
            RamTemp => s.ram_temp().and_then(|t| temp(Some(t), crate::RAM_LIMITS)),
            RamUsed if s.ram_total > 0.0 => gb(s.ram_used, s.ram_total),
            RamUsage | RamUsed => None,
            Clock => Some((clock(), INK)),
            Played => s.played.map(|t| (duration(t), INK)),
        }
    }

    /// Como `value`, con un ejemplo cuando no hay lectura. Solo para la vista previa.
    pub fn sample_value(self, s: &Sample) -> (String, Rgb) {
        self.value(s).unwrap_or_else(|| {
            let t = match self {
                Fps => "144",
                FrameTime => "6.9 ms",
                VramUsage | RamUsage => "50%",
                RamTemp => "45°C",
                Played => "1 h 20 min",
                _ => "8.0 / 16.0 GB",
            };
            (t.into(), INK)
        })
    }
}

/// Hora actual, en 12 o 24 horas según esté configurado Windows.
fn clock() -> String {
    use windows_sys::Win32::Globalization::{GetTimeFormatEx, TIME_NOSECONDS};
    let mut b = [0u16; 32];
    let n = unsafe { GetTimeFormatEx(std::ptr::null(), TIME_NOSECONDS, std::ptr::null(), std::ptr::null(), b.as_mut_ptr(), b.len() as i32) };
    String::from_utf16_lossy(&b[..(n - 1).max(0) as usize])
}

fn duration(t: std::time::Duration) -> String {
    match t.as_secs() / 60 {
        m if m < 60 => format!("{m} min"),
        m => format!("{} h {:02} min", m / 60, m % 60),
    }
}

pub const PRESETS: [(&str, &[&[Item]]); 4] = [
    ("Completo", &[
        &[Fps, FrameTime],
        &[CpuUsage, CpuTemp, CpuPower, CpuClock],
        &[GpuUsage, GpuTemp, GpuPower, GpuClock],
        &[VramUsage, VramUsed],
        &[RamUsage, RamTemp, RamUsed],
        &[Clock, Played],
    ]),
    ("Compacto", &[&[Fps], &[CpuUsage, CpuTemp], &[GpuUsage, GpuTemp], &[Clock]]),
    ("Barra", &[&[Fps, CpuUsage, CpuTemp, GpuUsage, GpuTemp, VramUsage, RamUsage, Clock]]),
    ("Solo FPS", &[&[Fps]]),
];

pub fn preset(i: usize) -> Rows {
    PRESETS[i].1.iter().map(|r| r.to_vec()).collect()
}

/// Quita repetidos y filas vacías.
pub fn tidy(rows: &mut Rows) {
    let mut seen = vec![];
    for r in rows.iter_mut() {
        r.retain(|i| !seen.contains(i) && { seen.push(*i); true });
    }
    rows.retain(|r| !r.is_empty());
}

/// Dónde cae lo que se arrastra; los índices son los de antes de moverlo.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Target {
    /// Delante del dato `1` de la fila `0`.
    In(usize, usize),
    /// En una fila propia, delante de la fila dada.
    NewRow(usize),
}

/// Mueve (o añade) `items` a `to`; sin destino, los quita.
pub fn place(rows: &Rows, items: &[Item], to: Option<Target>) -> Rows {
    let mut out: Rows = vec![];
    for r in 0..=rows.len() {
        if to == Some(Target::NewRow(r)) {
            out.push(items.to_vec());
        }
        let Some(row) = rows.get(r) else { break };
        let mut new = vec![];
        for i in 0..=row.len() {
            if to == Some(Target::In(r, i)) {
                new.extend(items);
            }
            new.extend(row.get(i).filter(|x| !items.contains(x)));
        }
        out.push(new);
    }
    tidy(&mut out);
    out
}

/// Sitio natural de un dato que se añade con un clic: junto a los de su grupo.
pub fn natural(rows: &Rows, item: Item) -> Target {
    for (r, row) in rows.iter().enumerate() {
        if let Some(last) = row.iter().rposition(|x| x.group() == item.group()) {
            let next = row.iter().position(|x| x.group() == item.group() && *x > item);
            return Target::In(r, next.unwrap_or(last + 1));
        }
    }
    Target::NewRow(rows.len())
}

/// Texto ya colocado, en píxeles desde la esquina del bloque.
#[derive(Clone, Debug)]
pub struct Cell {
    pub text: String,
    pub color: Rgb,
    pub item: Item,
    /// Es la etiqueta que antecede a `item`, no su valor.
    pub label: bool,
    pub row: usize,
    /// Posición de `item` en su fila.
    pub index: usize,
    /// Inicio y ancho del sitio reservado.
    pub x: f32,
    pub w: f32,
    pub align_right: bool,
}

pub struct Block {
    pub w: f32,
    pub h: f32,
    pub line: f32,
    /// Margen por encima de la primera fila.
    pub top: f32,
    pub cells: Vec<Cell>,
}

/// Reparte los datos en columnas. `measure` da el ancho de un texto ya escalado por `k`.
pub fn arrange(
    rows: &Rows,
    value: impl Fn(Item) -> Option<(String, Rgb)>,
    measure: impl Fn(&str) -> f32,
    k: f32,
) -> Block {
    let px = |v: f32| (v * k).round();
    let (pad, gap, line) = (px(PAD), px(GAP), px(LINE).max(1.0));
    let mut table: Vec<Vec<Cell>> = vec![];
    for row in rows {
        let mut cells: Vec<Cell> = vec![];
        for (index, &item) in row.iter().enumerate() {
            let Some((text, color)) = value(item) else { continue };
            // La hora en formato de 12 horas es más larga que su modelo.
            let w = measure(item.widest()).max(measure(&text));
            let cell = Cell {
                text, color, item, index, w,
                label: false,
                row: table.len(),
                x: 0.0,
                align_right: true,
            };
            if cells.last().is_none_or(|c| c.item.group() != item.group()) {
                // Las etiquetas a media fila van pegadas a su dato y algo separadas del anterior.
                let first = cells.is_empty();
                cells.push(Cell {
                    text: item.group().into(),
                    color: item.color(),
                    label: true,
                    w: measure(item.group()) + if first { 0.0 } else { px(8.0) },
                    align_right: !first,
                    ..cell.clone()
                });
            }
            cells.push(cell);
        }
        if !cells.is_empty() {
            table.push(cells);
        }
    }

    let floats = |row: &[Cell], i: usize| i + 1 == row.len() && row[i].item.floats();
    let mut cols: Vec<f32> = vec![];
    for row in &table {
        for (i, c) in row.iter().enumerate() {
            if i == cols.len() {
                cols.push(0.0);
            }
            if !floats(row, i) {
                cols[i] = cols[i].max(c.w);
            }
        }
    }
    let starts: Vec<f32> = cols
        .iter()
        .scan(pad, |x, w| {
            let start = *x;
            *x += w + gap;
            Some(start)
        })
        .collect();
    let mut right = 0f32;
    for row in &table {
        for (i, c) in row.iter().enumerate() {
            right = right.max(starts[i] + if floats(row, i) { c.w } else { cols[i] });
        }
    }
    let h = line * table.len() as f32 + pad;
    for row in &mut table {
        for i in 0..row.len() {
            if floats(row, i) {
                row[i].x = right - row[i].w;
            } else {
                (row[i].x, row[i].w) = (starts[i], cols[i]);
            }
        }
    }
    Block { w: (right + pad).ceil(), h, line, top: (pad / 2.0).floor(), cells: table.into_iter().flatten().collect() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn block(rows: &Rows, s: &Sample) -> Block {
        arrange(rows, |i| i.value(s), |t| t.chars().count() as f32 * 8.0, 1.0)
    }

    #[test]
    fn missing_data() {
        let s = Sample { ram_total: 32.0, ram_used: 16.0, ..Default::default() };
        let b = block(&preset(0), &s);
        // Sin juego ni GPU no hay FPS ni VRAM, pero CPU y GPU muestran guiones.
        let labels: Vec<_> = b.cells.iter().filter(|c| c.label).map(|c| c.text.as_str()).collect();
        assert_eq!(labels, ["CPU", "GPU", "RAM", "HORA"]);
        assert_eq!(b.cells[2].text, "–°C");
        assert_eq!(b.cells.last().unwrap().row, 3);
        assert_eq!(b.cells.last().unwrap().item, Clock);
        assert!(block(&vec![], &s).cells.is_empty());
        assert!(Item::ALL.iter().all(|i| !i.sample_value(&s).0.is_empty()));
    }

    #[test]
    fn cells_never_overlap() {
        let s = Sample { ram_total: 32.0, fps: Some(100.0), ..Default::default() };
        let mut all: Vec<Rows> = (0..PRESETS.len()).map(preset).collect();
        all.push(vec![Item::ALL.to_vec(), vec![RamUsed], vec![VramUsed, Fps], vec![GpuTemp]]);
        for rows in all {
            let b = arrange(&rows, |i| Some(i.sample_value(&s)), |t| t.chars().count() as f32 * 8.0, 1.3);
            for w in b.cells.windows(2).filter(|w| w[0].row == w[1].row) {
                assert!(w[0].x + w[0].w <= w[1].x, "{w:?}");
            }
            assert!(b.cells.iter().all(|c| c.x + c.w <= b.w));
        }
    }

    #[test]
    fn times() {
        let t = |m: u64| duration(std::time::Duration::from_secs(m * 60 + 59));
        assert_eq!([t(0), t(59), t(65), t(600)], ["0 min", "59 min", "1 h 05 min", "10 h 00 min"]);
        assert!(clock().contains(|c: char| c.is_ascii_digit()) && !clock().contains('\0'));
    }

    #[test]
    fn moving() {
        let rows = vec![vec![Fps], vec![CpuUsage, CpuTemp, CpuPower]];
        let go = |items: &[Item], t| place(&rows, items, t);
        assert_eq!(go(&[CpuUsage], Some(Target::In(1, 3))), [vec![Fps], vec![CpuTemp, CpuPower, CpuUsage]]);
        assert_eq!(go(&[CpuPower], Some(Target::In(1, 0))), [vec![Fps], vec![CpuPower, CpuUsage, CpuTemp]]);
        // Soltarlo donde estaba no cambia nada.
        assert_eq!(go(&[CpuTemp], Some(Target::In(1, 1))), rows);
        assert_eq!(go(&[CpuTemp], Some(Target::In(1, 2))), rows);
        // Una fila que se queda vacía desaparece.
        assert_eq!(go(&[Fps], Some(Target::In(1, 0))), [vec![Fps, CpuUsage, CpuTemp, CpuPower]]);
        assert_eq!(go(&[Fps], Some(Target::NewRow(2))), [vec![CpuUsage, CpuTemp, CpuPower], vec![Fps]]);
        assert_eq!(go(&[CpuUsage, CpuTemp, CpuPower], None), [vec![Fps]]);
        assert_eq!(natural(&rows, CpuClock), Target::In(1, 3));
        assert_eq!(natural(&vec![vec![CpuPower]], CpuTemp), Target::In(0, 0));
        assert_eq!(natural(&rows, RamTemp), Target::NewRow(2));
    }
}

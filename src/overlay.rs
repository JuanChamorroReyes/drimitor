//! Overlay para juegos: ventana en capas, siempre encima y transparente a los clics.
//!
//! No inyecta nada en el juego. A cambio, no se ve sobre el modo de pantalla
//! completa *exclusiva* de juegos antiguos; ahí hay que usar "ventana sin bordes".

use crate::config::{Config, Corner};
use crate::sensors::Sample;
use crate::{Shared, level, wide};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: &str = "DrimitorOverlay";
/// El instalador lo envía para cerrar el programa antes de reemplazarlo.
pub const WM_QUIT_APP: u32 = WM_APP + 1;

type Rgb = [u8; 3];
const INK: Rgb = [0xEF, 0xEF, 0xEF];
const COLS: usize = 4;

struct Row {
    label: &'static str,
    color: Rgb,
    cells: Vec<(String, Rgb)>,
    /// Texto que ocupa las columnas restantes (memorias).
    tail: Option<String>,
}

fn rows(s: &Sample, c: &Config) -> Vec<Row> {
    let n = |v: Option<f64>, unit: &str| match v {
        Some(v) => format!("{v:.0}{unit}"),
        None => format!("–{unit}"),
    };
    let ghz = |v: Option<f64>| v.map_or("– GHz".into(), |v| format!("{:.1} GHz", v / 1000.0));
    let temp = |v: Option<f64>, limits| {
        (n(v, "°C"), v.and_then(|v| level(v, limits)).map_or(INK, |l| l.color))
    };
    let g = &s.gpu;
    let mut out = vec![];
    if c.show_fps && let Some(fps) = s.fps {
        out.push(Row {
            label: "FPS",
            color: INK,
            cells: vec![(format!("{fps:.0}"), INK)],
            tail: Some(format!("{:.1} ms", 1000.0 / fps)),
        });
    }
    if c.show_cpu {
        out.push(Row {
            label: "CPU",
            color: crate::CPU_COLOR,
            cells: vec![
                (n(s.cpu_usage, "%"), INK),
                temp(s.cpu_temp, crate::CPU_LIMITS),
                (n(s.cpu_power, " W"), INK),
                (ghz(s.cpu_mhz), INK),
            ],
            tail: None,
        });
    }
    if c.show_gpu {
        out.push(Row {
            label: "GPU",
            color: crate::GPU_COLOR,
            cells: vec![
                (n(g.usage, "%"), INK),
                temp(g.temp, crate::GPU_LIMITS),
                (n(g.power, " W"), INK),
                (ghz(g.core_mhz), INK),
            ],
            tail: None,
        });
    }
    let mut mem = |label, color, used: f64, total: f64, t: Option<f64>| {
        let mut cells = vec![(n(Some(used / total * 100.0), "%"), INK)];
        cells.extend(t.map(|_| temp(t, crate::RAM_LIMITS)));
        out.push(Row {
            label,
            color,
            cells,
            tail: Some(format!("{used:.1} / {total:.1} GB")),
        })
    };
    if c.show_vram
        && let (Some(u), Some(t)) = (g.vram_used, g.vram_total)
    {
        mem("VRAM", crate::GPU_COLOR, u, t, None);
    }
    if c.show_ram && s.ram_total > 0.0 {
        mem("RAM", crate::RAM_COLOR, s.ram_used, s.ram_total, s.ram_temp());
    }
    out
}

/// Ventana que cubre todo su monitor y no es el escritorio ni una ventana maximizada normal.
fn fullscreen_monitor() -> Option<HMONITOR> {
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() {
            return None;
        }
        let mut class = [0u16; 64];
        let len = GetClassNameW(w, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        let class = String::from_utf16_lossy(&class[..len]);
        let shell = ["Progman", "WorkerW", "XamlExplorerHostIslandWindow", "Windows.UI.Core.CoreWindow"];
        if shell.contains(&class.as_str()) {
            return None;
        }
        // Maximizada con barra de título: con la barra de tareas oculta también cubre el monitor.
        if IsZoomed(w) != 0 && GetWindowLongW(w, GWL_STYLE) as u32 & WS_CAPTION == WS_CAPTION {
            return None;
        }
        let mon = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mut r: RECT = std::mem::zeroed();
        GetWindowRect(w, &mut r);
        let m = monitor_rect(mon);
        (r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom)
            .then_some(mon)
    }
}

fn monitor_rect(mon: HMONITOR) -> RECT {
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        mi.rcMonitor
    }
}

/// Mezcla texto (cobertura 0-255) sobre fondo translúcido; devuelve BGRA premultiplicado.
fn blend(cov: u8, color: Rgb, bg_alpha: f32) -> u32 {
    const BG: f32 = 16.0;
    let c = cov as f32 / 255.0;
    let rest = bg_alpha * (1.0 - c);
    let ch = |v: u8| (v as f32 * c + BG * rest).round() as u32;
    let a = ((c + rest) * 255.0).round() as u32;
    a << 24 | ch(color[0]) << 16 | ch(color[1]) << 8 | ch(color[2])
}

unsafe fn draw(hwnd: HWND, rows: &[Row], cfg: &Config, mon: HMONITOR) {
    unsafe {
        let (mut dx, mut dy) = (96, 96);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let k = dx as f32 / 96.0 * cfg.scale;
        let px = |v: f32| (v * k).round() as i32;

        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let font = CreateFontW(
            -px(15.0), 0, 0, 0, FW_SEMIBOLD as i32, 0, 0, 0,
            DEFAULT_CHARSET as u32, 0, 0, ANTIALIASED_QUALITY as u32, 0,
            wide("Segoe UI").as_ptr(),
        );
        let old_font = SelectObject(dc, font);
        let width = |s: &str| {
            let w: Vec<u16> = s.encode_utf16().collect();
            let mut z = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32, &mut z);
            z.cx
        };
        // Columnas de ancho fijo para que los números no bailen.
        let (pad, gap, line) = (px(9.0), px(12.0), px(21.0));
        let mut right = [0i32; COLS];
        let mut x = pad + width("VRAM");
        for (r, t) in right.iter_mut().zip(["100%", "100°C", "888 W", "8.8 GHz"]) {
            x += gap + width(t);
            *r = x;
        }
        let (w, h) = (x + pad, line * rows.len() as i32 + pad);

        let mut bmi: BITMAPINFO = std::mem::zeroed();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..std::mem::zeroed()
        };
        let mut bits = null_mut();
        let bmp = CreateDIBSection(dc, &bmi, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if !bmp.is_null() {
            let old_bmp = SelectObject(dc, bmp);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0x00FF_FFFF);
            // Se dibuja en blanco sobre negro para obtener la cobertura del texto,
            // y se anota el color de cada tramo para teñirlo después.
            let mut spans: Vec<(i32, i32, i32, Rgb)> = vec![];
            let mut put = |text: &str, x: i32, row: i32, color: Rgb, align_right: bool| {
                let tw = width(text);
                let x = if align_right { x - tw } else { x };
                let t: Vec<u16> = text.encode_utf16().collect();
                TextOutW(dc, x, pad / 2 + row * line, t.as_ptr(), t.len() as i32);
                spans.push((row, x - 1, x + tw + 1, color));
            };
            for (i, r) in rows.iter().enumerate() {
                let i = i as i32;
                put(r.label, pad, i, r.color, false);
                for (c, (text, color)) in r.cells.iter().enumerate() {
                    put(text, right[c], i, *color, true);
                }
                if let Some(t) = &r.tail {
                    put(t, right[COLS - 1], i, INK, true);
                }
            }
            GdiFlush();
            let buf = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (w * h) as usize);
            for (i, p) in buf.iter_mut().enumerate() {
                let (x, y) = (i as i32 % w, i as i32 / w);
                let cov = (*p >> 8) as u8;
                let color = if cov == 0 {
                    INK
                } else {
                    let row = (y - pad / 2) / line;
                    spans.iter().find(|s| s.0 == row && x >= s.1 && x < s.2).map_or(INK, |s| s.3)
                };
                *p = blend(cov, color, cfg.opacity);
            }

            let m = monitor_rect(mon);
            let off = px(12.0);
            let (l, r) = (m.left + off, m.right - w - off);
            let (t, b) = (m.top + off, m.bottom - h - off);
            let pos = match cfg.corner {
                Corner::TopLeft => POINT { x: l, y: t },
                Corner::TopRight => POINT { x: r, y: t },
                Corner::BottomLeft => POINT { x: l, y: b },
                Corner::BottomRight => POINT { x: r, y: b },
            };
            let bf = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let (size, origin) = (SIZE { cx: w, cy: h }, POINT { x: 0, y: 0 });
            UpdateLayeredWindow(hwnd, screen, &pos, &size, dc, &origin, 0, &bf, ULW_ALPHA);
            SelectObject(dc, old_bmp);
            DeleteObject(bmp);
        }
        SelectObject(dc, old_font);
        DeleteObject(font);
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
    }
}

pub fn run(shared: Arc<Shared>) {
    unsafe {
        let class = wide(CLASS);
        let inst = GetModuleHandleW(null());
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(DefWindowProcW);
        wc.hInstance = inst;
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            class.as_ptr(),
            wide("Drimitor Overlay").as_ptr(),
            WS_POPUP,
            0, 0, 1, 1,
            null_mut(), null_mut(), inst, null(),
        );
        if hwnd.is_null() {
            return;
        }
        let mods = MOD_CONTROL | MOD_SHIFT | MOD_NOREPEAT;
        let hotkey_ok = RegisterHotKey(null_mut(), 1, mods, VK_F10 as u32) != 0;
        shared.hotkey_failed.store(!hotkey_ok, std::sync::atomic::Ordering::Relaxed);
        SetTimer(null_mut(), 0, 250, None);

        let mut drawn: Option<(u64, Config, isize)> = None;
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_HOTKEY {
                let cfg = {
                    let mut c = shared.config.lock().unwrap();
                    c.overlay_enabled ^= true;
                    c.clone()
                };
                cfg.save();
                if let Some(ctx) = shared.ctx.get() {
                    ctx.request_repaint();
                }
            } else if msg.hwnd == hwnd && msg.message == WM_QUIT_APP {
                crate::fps::stop();
                std::process::exit(0);
            } else if msg.message != WM_TIMER || !msg.hwnd.is_null() {
                DispatchMessageW(&msg);
                continue;
            }

            let cfg = shared.config.lock().unwrap().clone();
            let mon = if !cfg.overlay_enabled {
                None
            } else if cfg.only_fullscreen {
                fullscreen_monitor()
            } else {
                fullscreen_monitor()
                    .or_else(|| Some(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)))
            };
            let (seq, lines) = {
                let st = shared.state.lock().unwrap();
                (st.seq, rows(&st.now, &cfg))
            };
            let Some(mon) = mon.filter(|_| seq > 0 && !lines.is_empty()) else {
                if drawn.take().is_some() {
                    ShowWindow(hwnd, SW_HIDE);
                }
                continue;
            };
            let key = (seq, cfg, mon as isize);
            if drawn.as_ref() != Some(&key) {
                draw(hwnd, &lines, &key.1, mon);
                drawn = Some(key);
            }
            // Reafirma la posición: algunos juegos también se ponen "siempre encima".
            let flags = SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW;
            SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, flags);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blend_is_premultiplied() {
        assert_eq!(blend(255, [1, 2, 3], 0.5), 0xFF01_0203);
        assert_eq!(blend(0, INK, 0.0), 0);
        for cov in 0..=255 {
            let p = blend(cov, [255; 3], 0.6);
            assert!((p & 0xFF) <= p >> 24);
        }
    }

    #[test]
    fn rows_follow_toggles_and_missing_data() {
        let s = Sample { ram_total: 32.0, ram_used: 16.0, ..Default::default() };
        let mut c = Config::default();
        // Sin GPU no hay fila de VRAM, pero CPU/GPU muestran guiones.
        assert_eq!(rows(&s, &c).iter().map(|r| r.label).collect::<Vec<_>>(), ["CPU", "GPU", "RAM"]);
        assert_eq!(rows(&s, &c)[0].cells[1].0, "–°C");
        c.show_cpu = false;
        c.show_gpu = false;
        c.show_ram = false;
        assert!(rows(&s, &c).is_empty());
    }
}

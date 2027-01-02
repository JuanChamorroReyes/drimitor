//! Overlay para juegos: ventana en capas, siempre encima y transparente a los clics.
//!
//! No inyecta nada en el juego. A cambio, no se ve sobre el modo de pantalla
//! completa *exclusiva* de juegos antiguos; ahí hay que usar "ventana sin bordes".

use crate::config::Config;
use crate::layout::{self, Block, INK, Rgb};
use crate::{Shared, theme, wide};
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows_sys::Win32::System::Threading::{GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const CLASS: &str = "DrimitorOverlay";
/// El instalador lo envía para cerrar el programa antes de reemplazarlo.
pub const WM_QUIT_APP: u32 = WM_APP + 1;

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

/// Cuánto lleva abierto el programa en primer plano.
fn played() -> Option<Duration> {
    unsafe {
        let w = GetForegroundWindow();
        let mut class = [0u16; 32];
        let len = GetClassNameW(w, class.as_mut_ptr(), class.len() as i32).max(0) as usize;
        // Las apps de la Tienda van dentro de un marco de Windows, abierto desde mucho antes.
        if String::from_utf16_lossy(&class[..len]) == "ApplicationFrameWindow" {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        age(pid)
    }
}

/// Tiempo desde que se abrió un proceso.
fn age(pid: u32) -> Option<Duration> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() {
            return None;
        }
        let mut t: [FILETIME; 5] = std::mem::zeroed();
        let [start, end, kernel, user, now] = &mut t;
        let ok = GetProcessTimes(p, start, end, kernel, user) != 0;
        CloseHandle(p);
        GetSystemTimeAsFileTime(now);
        let ticks = |t: &FILETIME| (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64;
        // FILETIME cuenta de 100 en 100 nanosegundos.
        ok.then(|| Duration::from_micros(ticks(now).saturating_sub(ticks(start)) / 10))
    }
}

pub fn monitor_rect(mon: HMONITOR) -> RECT {
    unsafe {
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = size_of::<MONITORINFO>() as u32;
        GetMonitorInfoW(mon, &mut mi);
        mi.rcMonitor
    }
}

/// Esquina superior izquierda de algo de tamaño `size` situado en `pos` (0 a 1), con margen.
pub fn place(m: RECT, size: (i32, i32), pos: [f32; 2], k: f32) -> POINT {
    let off = (layout::MARGIN * k).round() as i32;
    let at = |from: i32, to: i32, size: i32, t: f32| {
        from + off + ((to - from - size - 2 * off).max(0) as f32 * t).round() as i32
    };
    POINT { x: at(m.left, m.right, size.0, pos[0]), y: at(m.top, m.bottom, size.1, pos[1]) }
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

unsafe fn draw(hwnd: HWND, arrange: impl FnOnce(&dyn Fn(&str) -> f32, f32) -> Block, cfg: &Config, mon: HMONITOR) {
    unsafe {
        let (mut dx, mut dy) = (96, 96);
        GetDpiForMonitor(mon, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        let k = dx as f32 / 96.0 * cfg.scale;
        let px = |v: f32| (v * k).round() as i32;

        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        let font = CreateFontW(
            -px(layout::FONT), 0, 0, 0, FW_SEMIBOLD as i32, 0, 0, 0,
            DEFAULT_CHARSET as u32, 0, 0, ANTIALIASED_QUALITY as u32, 0,
            wide(theme::GEIST_SEMIBOLD_NAME).as_ptr(),
        );
        let old_font = SelectObject(dc, font);
        let width = |s: &str| {
            let w: Vec<u16> = s.encode_utf16().collect();
            let mut z = SIZE { cx: 0, cy: 0 };
            GetTextExtentPoint32W(dc, w.as_ptr(), w.len() as i32, &mut z);
            z.cx
        };
        let block = arrange(&|t| width(t) as f32, k);
        let (w, h, line) = (block.w as i32, block.h as i32, block.line as i32);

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
            for c in &block.cells {
                let (tw, row) = (width(&c.text), c.row as i32);
                let x = if c.align_right { (c.x + c.w) as i32 - tw } else { c.x as i32 };
                let t: Vec<u16> = c.text.encode_utf16().collect();
                TextOutW(dc, x, block.top as i32 + row * line, t.as_ptr(), t.len() as i32);
                spans.push((row, x - 1, x + tw + 1, c.color));
            }
            GdiFlush();
            let buf = std::slice::from_raw_parts_mut(bits.cast::<u32>(), (w * h) as usize);
            for (i, p) in buf.iter_mut().enumerate() {
                let (x, y) = (i as i32 % w, i as i32 / w);
                let cov = (*p >> 8) as u8;
                let color = if cov == 0 {
                    INK
                } else {
                    let row = (y - block.top as i32) / line;
                    spans.iter().find(|s| s.0 == row && x >= s.1 && x < s.2).map_or(INK, |s| s.3)
                };
                *p = blend(cov, color, cfg.opacity);
            }

            let pos = place(monitor_rect(mon), (w, h), cfg.pos, k);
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
        // Solo para este proceso; si fallara, Windows usa otra fuente.
        let font = theme::GEIST_SEMIBOLD;
        let mut added = 0;
        AddFontMemResourceEx(font.as_ptr().cast(), font.len() as u32, null(), &raw mut added);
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

        let mut drawn: Option<(u64, Config, isize, bool)> = None;
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if msg.message == WM_HOTKEY {
                crate::tray::toggle_overlay(&shared);
            } else if msg.hwnd == hwnd && msg.message == WM_QUIT_APP {
                crate::tray::quit();
            } else if msg.message != WM_TIMER || !msg.hwnd.is_null() {
                DispatchMessageW(&msg);
                continue;
            }

            let cfg = shared.config.lock().unwrap().clone();
            // «Ver en mi pantalla»: se muestra un momento aunque no haya ningún juego.
            let testing = shared.test_until.lock().unwrap().is_some_and(|t| Instant::now() < t);
            let game = if testing || cfg.overlay_enabled { fullscreen_monitor() } else { None };
            let mon = if testing {
                Some(MonitorFromWindow(GetForegroundWindow(), MONITOR_DEFAULTTOPRIMARY))
            } else if !cfg.overlay_enabled {
                None
            } else if cfg.only_fullscreen {
                game
            } else {
                game.or_else(|| Some(MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY)))
            };
            shared.screen.store(mon.map_or(0, |m| m as isize), std::sync::atomic::Ordering::Relaxed);
            let (seq, mut now) = {
                let st = shared.state.lock().unwrap();
                (st.seq, st.now.clone())
            };
            if game.is_some() {
                now.played = played();
            }
            let value = |i: layout::Item| if testing { Some(i.sample_value(&now)) } else { i.value(&now) };
            let empty = !cfg.rows.iter().flatten().any(|i| value(*i).is_some());
            let Some(mon) = mon.filter(|_| seq > 0 && !empty) else {
                if drawn.take().is_some() {
                    ShowWindow(hwnd, SW_HIDE);
                }
                continue;
            };
            let key = (seq, cfg, mon as isize, testing);
            if drawn.as_ref() != Some(&key) {
                draw(hwnd, |measure, k| layout::arrange(&key.1.rows, value, measure, k), &key.1, mon);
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
    fn age_of_a_process() {
        std::thread::sleep(Duration::from_millis(50));
        let t = age(std::process::id()).unwrap();
        assert!(t >= Duration::from_millis(50) && t < Duration::from_secs(600), "{t:?}");
        assert!(age(u32::MAX).is_none());
    }

    #[test]
    fn blend_is_premultiplied() {
        assert_eq!(blend(255, [1, 2, 3], 0.5), 0xFF01_0203);
        assert_eq!(blend(0, INK, 0.0), 0);
        for cov in 0..=255 {
            let p = blend(cov, [255; 3], 0.6);
            assert!((p & 0xFF) <= p >> 24);
        }
    }
}

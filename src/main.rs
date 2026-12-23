#![cfg_attr(not(test), windows_subsystem = "windows")]

mod config;
mod fps;
mod overlay;
mod pawnio;
mod sensors;
mod ui;

use std::ptr::{null, null_mut};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::*;
use windows_sys::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

pub const TITLE: &str = "Drimitor";

// Colores por entidad, validados para daltonismo sobre fondo oscuro.
pub const CPU_COLOR: [u8; 3] = [0x33, 0x8C, 0xED];
pub const GPU_COLOR: [u8; 3] = [0xE7, 0x66, 0x24];
pub const RAM_COLOR: [u8; 3] = [0x00, 0xA8, 0x88];

/// (alta, crítica) en °C.
pub const CPU_LIMITS: (f64, f64) = (85.0, 95.0);
pub const GPU_LIMITS: (f64, f64) = (80.0, 88.0);

pub const RAM_LIMITS: (f64, f64) = (70.0, 85.0);

pub struct Level {
    pub color: [u8; 3],
    pub text: &'static str,
}

pub fn level(temp: f64, (high, critical): (f64, f64)) -> Option<Level> {
    if temp >= critical {
        Some(Level { color: [0xFF, 0x5A, 0x5A], text: "Crítica" })
    } else if temp >= high {
        Some(Level { color: [0xFB, 0xB3, 0x15], text: "Alta" })
    } else {
        None
    }
}

#[derive(Default)]
pub struct Shared {
    pub state: Mutex<sensors::State>,
    pub config: Mutex<config::Config>,
    pub ctx: OnceLock<eframe::egui::Context>,
    pub hotkey_failed: AtomicBool,
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn is_admin() -> bool {
    unsafe { IsUserAnAdmin() != 0 }
}

/// Lanza otra copia elevada. Devuelve false si el usuario rechaza el aviso de UAC.
pub fn relaunch_as_admin() -> bool {
    let Ok(exe) = std::env::current_exe() else { return false };
    let r = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("runas").as_ptr(),
            wide(&exe.to_string_lossy()).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    r as isize > 32
}

/// Una sola instancia. Espera un poco por si la anterior se está cerrando para elevarse.
fn acquire_instance() -> bool {
    for _ in 0..15 {
        unsafe {
            let h = CreateMutexW(null(), 0, wide("Local\\DrimitorInstance").as_ptr());
            let err = GetLastError();
            if !h.is_null() && err != ERROR_ALREADY_EXISTS {
                return true; // El handle se mantiene hasta que termina el proceso.
            }
            if !h.is_null() {
                CloseHandle(h);
            }
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

/// `--dump`: imprime una lectura y termina. Útil para diagnosticar sensores.
fn dump() {
    let mut r = sensors::Reader::new();
    let i = r.info();
    std::thread::sleep(Duration::from_secs(1));
    let s = r.sample();
    println!("{}\n{}\n{}", i.cpu, i.gpu, i.ram);
    println!("Temperatura CPU: {:?} | admin: {}", r.temp_status(), is_admin());
    for (g, n, v, u) in s.rows() {
        println!("{g:<6} {n:<24} {}", v.map_or("n/d".into(), |v| format!("{v:.1} {u}")));
    }
}

fn main() -> eframe::Result {
    if std::env::args().any(|a| a == "--dump") {
        dump();
        return Ok(());
    }
    if !acquire_instance() {
        unsafe {
            let w = FindWindowW(null(), wide(TITLE).as_ptr());
            if !w.is_null() {
                ShowWindow(w, SW_RESTORE);
                SetForegroundWindow(w);
            }
        }
        return Ok(());
    }
    // Antes de crear ninguna ventana, para que el overlay use píxeles reales.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };

    let shared = Arc::new(Shared {
        config: Mutex::new(config::Config::load()),
        ..Default::default()
    });
    if is_admin() {
        std::thread::spawn(fps::run);
    }
    let s = shared.clone();
    std::thread::spawn(move || sensors::run(s));
    let s = shared.clone();
    std::thread::spawn(move || overlay::run(s));

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1000.0, 760.0])
            .with_min_inner_size([760.0, 480.0]),
        ..Default::default()
    };
    let r = eframe::run_native(TITLE, options, Box::new(move |cc| Ok(Box::new(ui::App::new(cc, shared)))));
    if is_admin() {
        fps::stop();
    }
    r
}

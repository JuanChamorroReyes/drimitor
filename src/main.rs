#![cfg_attr(not(test), windows_subsystem = "windows")]

mod config;
mod editor;
mod fps;
mod install;
mod layout;
mod net;
mod news;
mod overlay;
mod pawnio;
mod pet;
mod sensors;
mod setup;
mod theme;
mod tray;
mod ui;
mod update;

use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicIsize};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Dwm::*;
use windows_sys::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories};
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

/// IMAGE_LOAD_CONFIG_DIRECTORY64 con DependentLoadFlags = LOAD_LIBRARY_SEARCH_SYSTEM32:
/// Windows busca las DLL solo en System32 y nunca junto al .exe, donde alguien podría
/// dejar una falsa. El enlazador GNU no la declara; lo hace `tools/harden.ps1`.
#[repr(C, align(16))]
struct LoadConfig {
    size: u32,
    magic: [u8; 8],
    zero: [u8; 0x42],
    dependent_load_flags: u16,
    rest: [u8; 0xF0],
}

#[used]
static LOAD_CONFIG: LoadConfig = LoadConfig {
    size: 0x140,
    magic: *b"DRIMLOAD",
    zero: [0; 0x42],
    dependent_load_flags: LOAD_LIBRARY_SEARCH_SYSTEM32 as u16,
    rest: [0; 0xF0],
};
const _: () = assert!(std::mem::offset_of!(LoadConfig, dependent_load_flags) == 0x4E && size_of::<LoadConfig>() == 0x140);

#[derive(Default)]
pub struct Shared {
    pub state: Mutex<sensors::State>,
    pub config: Mutex<config::Config>,
    pub ctx: OnceLock<eframe::egui::Context>,
    pub hotkey_failed: AtomicBool,
    pub update: Mutex<update::Phase>,
    /// Monitor en el que se está viendo el overlay, o 0.
    pub screen: AtomicIsize,
    pub pet: Mutex<pet::State>,
    /// Hasta cuándo mostrar el overlay de prueba.
    pub test_until: Mutex<Option<std::time::Instant>>,
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

pub fn find_window(class: &[u16], title: Option<&[u16]>) -> HWND {
    unsafe { FindWindowW(class.as_ptr(), title.map_or(null(), |t| t.as_ptr())) }
}

/// Clase de las ventanas de winit: buscar solo por título encontraría también la
/// carpeta «Drimitor» abierta en el Explorador.
fn our_window(title: &[u16]) -> HWND {
    find_window(&wide("Window Class"), Some(title))
}

pub fn window_exists(title: &[u16]) -> bool {
    !our_window(title).is_null()
}

/// Esquinas redondeadas de Windows 11 en ventanas sin marco.
pub fn round_corners(title: &str) -> bool {
    let w = our_window(&wide(title));
    if w.is_null() {
        return false;
    }
    let round = DWMWCP_ROUND;
    let attr = DWMWA_WINDOW_CORNER_PREFERENCE as u32;
    unsafe { DwmSetWindowAttribute(w, attr, (&raw const round).cast(), 4) };
    true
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
            wide("--wait").as_ptr(),
            null(),
            SW_SHOWNORMAL,
        )
    };
    r as isize > 32
}

/// Una sola instancia. Si ya hay otra, se muestra esa. `wait`: la anterior se está
/// cerrando para elevarse, así que solo hay que esperar.
fn acquire_instance(wait: bool) -> bool {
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
            if !wait && tray::show_other() {
                return false;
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
    // Lo mismo para las DLL que se cargan ya en marcha.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) };
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |name: &str| args.iter().any(|a| a == name);
    if has("--dump") {
        dump();
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "--apply") {
        std::process::exit(install::apply(&args[1..]));
    }
    if has("--uninstall") {
        return setup::run(setup::Mode::Uninstall);
    }
    if has("--update") {
        return setup::run(setup::Mode::Update);
    }
    // El mismo .exe es el instalador cuando se llama Drimitor-Setup-x.y.z.exe.
    let name = std::env::current_exe().ok();
    let name = name.as_deref().and_then(|p| p.file_name()).unwrap_or_default();
    if has("--setup") || name.to_string_lossy().to_lowercase().contains("setup") {
        return setup::run(setup::Mode::Install);
    }
    if !acquire_instance(has("--wait")) {
        unsafe {
            let w = our_window(&wide(TITLE));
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
    let s = shared.clone();
    std::thread::spawn(move || tray::run(s));
    let s = shared.clone();
    std::thread::spawn(move || pet::run(s));
    let s = shared.clone();
    std::thread::spawn(move || update::watch(s));
    let minimized = has("--minimized");

    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_icon(theme::icon())
            .with_decorations(false)
            .with_inner_size([1000.0, 810.0])
            .with_min_inner_size([880.0, 480.0]),
        ..Default::default()
    };
    let r = eframe::run_native(TITLE, options, Box::new(move |cc| Ok(Box::new(ui::App::new(cc, shared, minimized)))));
    tray::remove();
    if is_admin() {
        fps::stop();
    }
    r
}

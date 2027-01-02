//! Icono junto al reloj: Drimitor sigue ahí cuando se cierra su ventana.

use crate::{Shared, find_window, is_admin, our_window, wide};
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, OnceLock};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CLASS: &str = "DrimitorTray";
/// Aviso de Windows: algo pasó con el icono.
const WM_ICON: u32 = WM_APP + 1;
/// Lo envía otra copia del programa para que se muestre esta.
const WM_SHOW_APP: u32 = WM_APP + 2;

const OPEN: usize = 1;
const OVERLAY: usize = 2;
const QUIT: usize = 3;

static SHARED: OnceLock<Arc<Shared>> = OnceLock::new();
/// Ventana dueña del icono; 0 mientras no haya icono.
static ICON: AtomicIsize = AtomicIsize::new(0);
/// Mensaje de Windows cuando la barra de tareas se crea de nuevo.
static TASKBAR: AtomicU32 = AtomicU32::new(0);

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut d: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
    d.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    d.hWnd = hwnd;
    d.uID = 1;
    d
}

/// Copia `s` y deja al menos un cero al final.
fn put(to: &mut [u16], s: &str) {
    let last = to.len() - 1;
    for (a, b) in to[..last].iter_mut().zip(s.encode_utf16()) {
        *a = b;
    }
}

unsafe fn add(hwnd: HWND) {
    unsafe {
        let mut d = data(hwnd);
        d.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        d.uCallbackMessage = WM_ICON;
        let (w, h) = (GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON));
        // El recurso 1 es el icono del .exe (ver build.rs).
        d.hIcon = LoadImageW(GetModuleHandleW(null()), 1 as _, IMAGE_ICON, w, h, LR_SHARED) as _;
        put(&mut d.szTip, crate::TITLE);
        if Shell_NotifyIconW(NIM_ADD, &d) != 0 {
            ICON.store(hwnd as isize, Relaxed);
            KillTimer(hwnd, 1);
        } else {
            // Al iniciar sesión la barra de tareas puede no estar lista todavía.
            SetTimer(hwnd, 1, 2000, None);
        }
    }
}

/// Si hay un icono desde el que volver a abrir la ventana.
pub fn ready() -> bool {
    ICON.load(Relaxed) != 0
}

/// Sin esto, el icono se queda a la vista hasta que se le pasa el ratón por encima.
pub fn remove() {
    let hwnd = ICON.swap(0, Relaxed);
    if hwnd != 0 {
        unsafe { Shell_NotifyIconW(NIM_DELETE, &data(hwnd as HWND)) };
    }
}

/// Explica, la primera vez, dónde quedó el programa.
pub fn hint() {
    let hwnd = ICON.load(Relaxed);
    if hwnd == 0 {
        return;
    }
    let mut d = data(hwnd as HWND);
    d.uFlags = NIF_INFO;
    d.dwInfoFlags = NIIF_USER | NIIF_RESPECT_QUIET_TIME;
    put(&mut d.szInfoTitle, "Drimitor sigue abierto");
    put(&mut d.szInfo, "Está en los iconos ocultos, junto al reloj. Para cerrarlo del todo, haz clic derecho y elige Salir.");
    unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
}

/// Oculta la ventana. Minimizada además de oculta, deja de dibujarse.
pub fn hide_window() {
    let w = our_window(&wide(crate::TITLE));
    unsafe {
        ShowWindow(w, SW_MINIMIZE);
        ShowWindow(w, SW_HIDE);
    }
}

pub fn show_window() {
    let w = our_window(&wide(crate::TITLE));
    unsafe {
        // SW_RESTORE también quitaría el maximizado a una ventana que ya se ve.
        ShowWindow(w, if IsIconic(w) != 0 { SW_RESTORE } else { SW_SHOW });
        SetForegroundWindow(w);
    }
}

/// Pide que se muestre a la copia que ya está abierta. Devuelve false si no hay a quién.
pub fn show_other() -> bool {
    let w = find_window(&wide(CLASS), None);
    if w.is_null() {
        return false;
    }
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        AllowSetForegroundWindow(pid);
        PostMessageW(w, WM_SHOW_APP, 0, 0) != 0
    }
}

pub fn toggle_overlay(shared: &Shared) {
    let cfg = {
        let mut c = shared.config.lock().unwrap();
        c.overlay_enabled ^= true;
        c.clone()
    };
    cfg.save();
    if let Some(ctx) = shared.ctx.get() {
        ctx.request_repaint();
    }
}

/// Cierra el programa del todo, desde cualquier hilo.
pub fn quit() -> ! {
    remove();
    if is_admin() {
        crate::fps::stop();
    }
    std::process::exit(0)
}

unsafe fn menu(hwnd: HWND) {
    let Some(shared) = SHARED.get() else { return };
    let on = shared.config.lock().unwrap().overlay_enabled;
    let chosen = unsafe {
        let m = CreatePopupMenu();
        AppendMenuW(m, MF_STRING, OPEN, wide("Abrir Drimitor").as_ptr());
        AppendMenuW(m, MF_STRING | if on { MF_CHECKED } else { 0 }, OVERLAY, wide("Overlay\tCtrl+Shift+F10").as_ptr());
        AppendMenuW(m, MF_SEPARATOR, 0, null());
        AppendMenuW(m, MF_STRING, QUIT, wide("Salir").as_ptr());
        SetMenuDefaultItem(m, OPEN as u32, 0);
        let mut at = POINT { x: 0, y: 0 };
        GetCursorPos(&mut at);
        // Sin estar en primer plano, el menú no se cierra al hacer clic fuera.
        SetForegroundWindow(hwnd);
        let chosen = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, at.x, at.y, 0, hwnd, null());
        DestroyMenu(m);
        chosen as usize
    };
    match chosen {
        OPEN => show_window(),
        OVERLAY => toggle_overlay(shared),
        QUIT => quit(),
        _ => {}
    }
}

unsafe extern "system" fn proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_ICON => match l as u32 {
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK => show_window(),
                WM_RBUTTONUP => menu(hwnd),
                _ => {}
            },
            WM_SHOW_APP => show_window(),
            WM_TIMER => add(hwnd),
            m if m != 0 && m == TASKBAR.load(Relaxed) => add(hwnd),
            _ => return DefWindowProcW(hwnd, msg, w, l),
        }
        0
    }
}

pub fn run(shared: Arc<Shared>) {
    let _ = SHARED.set(shared);
    unsafe {
        let class = wide(CLASS);
        let mut wc: WNDCLASSW = std::mem::zeroed();
        wc.lpfnWndProc = Some(proc);
        wc.hInstance = GetModuleHandleW(null());
        wc.lpszClassName = class.as_ptr();
        RegisterClassW(&wc);
        TASKBAR.store(RegisterWindowMessageW(wide("TaskbarCreated").as_ptr()), Relaxed);
        // Nunca se muestra, pero es una ventana normal: las de solo mensajes no reciben TaskbarCreated.
        let hwnd = CreateWindowExW(
            WS_EX_TOOLWINDOW, class.as_ptr(), null(), WS_POPUP, 0, 0, 0, 0,
            null_mut(), null_mut(), wc.hInstance, null(),
        );
        if hwnd.is_null() {
            return;
        }
        // Como administrador, Windows bloquearía estos avisos de programas sin permisos.
        for m in [WM_SHOW_APP, TASKBAR.load(Relaxed)] {
            ChangeWindowMessageFilterEx(hwnd, m, MSGFLT_ALLOW, null_mut());
        }
        add(hwnd);
        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            DispatchMessageW(&msg);
        }
    }
}

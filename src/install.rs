//! Instala, actualiza y desinstala. El trabajo lo hace un proceso elevado aparte
//! (`--apply …`) para que la ventana no necesite permisos ni se cierre.

use crate::{net, update, wide};
use std::fs;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use std::time::{Duration, Instant};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_DELAY_UNTIL_REBOOT, MoveFileExW};
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, SW_HIDE};

const EXE: &str = "drimitor.exe";
const UNINSTALL_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Drimitor";
const PAWNIO_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\PawnIO";
const TASK: &str = "Drimitor";
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

// Versión fijada con su hash: no se ejecuta nada distinto de lo que se probó.
const PAWNIO_URL: &str =
    "https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe";
const PAWNIO_SHA256: &str = "1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032";

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Options {
    pub desktop: bool,
    pub autostart: bool,
    pub driver: bool,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Job {
    Install(Options),
    Update,
    Uninstall,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Outcome {
    Done,
    /// Instalado, pero sin el driver de temperaturas.
    DoneWithoutDriver,
    Cancelled,
    Busy,
    Failed,
}

fn folder(csidl: u32) -> PathBuf {
    let mut buf = [0u16; 260];
    let r = unsafe { SHGetFolderPathW(null_mut(), csidl as i32, null_mut(), 0, buf.as_mut_ptr()) };
    let len = buf.iter().position(|&c| c == 0).unwrap_or(0);
    // Mejor detenerse que trabajar con permisos sobre una ruta relativa.
    assert!(r == 0 && len > 0, "Windows no dio la ruta de una carpeta del sistema");
    PathBuf::from(String::from_utf16_lossy(&buf[..len]))
}

fn dir() -> PathBuf {
    folder(CSIDL_PROGRAM_FILES).join("Drimitor")
}

pub fn exe() -> PathBuf {
    dir().join(EXE)
}

fn desktop_link() -> PathBuf {
    folder(CSIDL_COMMON_DESKTOPDIRECTORY).join("Drimitor.lnk")
}

fn menu_link() -> PathBuf {
    folder(CSIDL_COMMON_PROGRAMS).join("Drimitor.lnk")
}

pub fn system(program: &str) -> PathBuf {
    folder(CSIDL_SYSTEM).join(program)
}

fn read_registry(key: &str, value: &str) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut size = size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(key).as_ptr(),
            wide(value).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    let len = buf.iter().position(|&c| c == 0)?;
    (r == 0).then(|| String::from_utf16_lossy(&buf[..len]))
}

pub fn installed_version() -> Option<String> {
    read_registry(UNINSTALL_KEY, "DisplayVersion").filter(|_| exe().exists())
}

pub fn has_driver() -> bool {
    read_registry(PAWNIO_KEY, "DisplayVersion").is_some()
}

/// Opciones de la instalación actual, o las recomendadas si es la primera vez.
pub fn current_options() -> Options {
    if installed_version().is_some() {
        Options { desktop: desktop_link().exists(), autostart: has_task(), driver: !has_driver() }
    } else {
        Options { desktop: true, autostart: false, driver: !has_driver() }
    }
}

// ---------------------------------------------------------------- Lado sin permisos

/// Pide permiso (UAC), espera a que el proceso elevado termine y traduce el resultado.
pub fn run_elevated(job: Job) -> Outcome {
    let mut args = String::from("--apply ");
    match job {
        Job::Update => args += "update",
        Job::Uninstall => args += "uninstall",
        Job::Install(o) => {
            args += "install";
            for (on, name) in [(o.desktop, " desktop"), (o.autostart, " autostart"), (o.driver, " driver")] {
                if on {
                    args += name;
                }
            }
        }
    }
    let Ok(me) = std::env::current_exe() else { return Outcome::Failed };
    let Ok(_lock) = lock_self(&me) else { return Outcome::Failed };
    let (verb, file, args) = (wide("runas"), wide(&me.to_string_lossy()), wide(&args));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = args.as_ptr();
        info.nShow = SW_HIDE;
        if ShellExecuteExW(&mut info) == 0 {
            return if GetLastError() == ERROR_CANCELLED { Outcome::Cancelled } else { Outcome::Failed };
        }
        let mut code = 1;
        WaitForSingleObject(info.hProcess, INFINITE);
        GetExitCodeProcess(info.hProcess, &mut code);
        CloseHandle(info.hProcess);
        match code {
            0 => Outcome::Done,
            2 => Outcome::Busy,
            3 => Outcome::DoneWithoutDriver,
            _ => Outcome::Failed,
        }
    }
}

/// Fuera de Archivos de programa cualquiera podría cambiar el .exe entre que se pide el
/// permiso y se usa: se bloquea hasta terminar.
fn lock_self(me: &Path) -> std::io::Result<Option<fs::File>> {
    if me.starts_with(dir()) { Ok(None) } else { update::lock(me).map(Some) }
}

pub fn delete_settings() {
    if let Some(p) = std::env::var_os("APPDATA") {
        let dir = PathBuf::from(p).join("Drimitor");
        for name in ["config.json", crate::pet::FILE] {
            let _ = fs::remove_file(dir.join(name));
        }
        let _ = fs::remove_dir(dir);
    }
}

// ---------------------------------------------------------------- Lado elevado

/// Punto de entrada de `--apply`. Devuelve el código de salida del proceso.
pub fn apply(args: &[String]) -> i32 {
    let Ok(_lock) = std::env::current_exe().and_then(|me| lock_self(&me)) else { return 1 };
    let has = |name: &str| args.iter().any(|a| a == name);
    if !close_running() {
        return 2;
    }
    let result = match args.first().map(String::as_str) {
        Some("install") => install(Some(Options {
            desktop: has("desktop"),
            autostart: has("autostart"),
            driver: has("driver"),
        })),
        Some("update") => install(None),
        Some("uninstall") => uninstall(),
        _ => return 1,
    };
    match result {
        Ok(()) if has("driver") && !has_driver() && install_driver().is_none() => 3,
        Ok(()) => 0,
        Err(_) => 1,
    }
}

/// Pide al programa abierto que se cierre y espera a que lo haga.
fn close_running() -> bool {
    let class = wide(crate::overlay::CLASS);
    let start = Instant::now();
    loop {
        let w = crate::find_window(&class, None);
        if w.is_null() {
            return true;
        }
        if start.elapsed() > Duration::from_secs(10) {
            return false;
        }
        unsafe { PostMessageW(w, crate::overlay::WM_QUIT_APP, 0, 0) };
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn delete_on_reboot(p: &Path) {
    unsafe { MoveFileExW(wide(&p.to_string_lossy()).as_ptr(), null(), MOVEFILE_DELAY_UNTIL_REBOOT) };
}

/// `options` es None al actualizar: se respeta lo que ya eligió el usuario.
fn install(options: Option<Options>) -> std::io::Result<()> {
    let (dir, exe) = (dir(), exe());
    fs::create_dir_all(&dir)?;
    // Se copia aparte y se cambia al final: un corte a medias no deja el programa roto.
    let (new, old) = (dir.join("drimitor.new"), dir.join("drimitor.old"));
    fs::copy(std::env::current_exe()?, &new)?;
    let _ = fs::remove_file(&old);
    let had_old = exe.exists();
    if had_old {
        fs::rename(&exe, &old)?;
    }
    if let Err(e) = fs::rename(&new, &exe) {
        if had_old {
            let _ = fs::rename(&old, &exe);
        }
        return Err(e);
    }
    if had_old && fs::remove_file(&old).is_err() {
        delete_on_reboot(&old);
    }
    register(&exe)?;
    if let Some(o) = options {
        shortcut(&menu_link(), &exe)?;
        if o.desktop {
            shortcut(&desktop_link(), &exe)?;
        } else {
            let _ = fs::remove_file(desktop_link());
        }
        if o.autostart {
            create_task(&dir, &exe)?;
        } else {
            delete_task();
        }
    }
    Ok(())
}

fn uninstall() -> std::io::Result<()> {
    delete_task();
    for link in [desktop_link(), menu_link()] {
        let _ = fs::remove_file(link);
    }
    // Solo se borra lo que puso el instalador; si hay algo más, la carpeta se queda.
    for name in ["drimitor.new", "drimitor.old"] {
        let _ = fs::remove_file(dir().join(name));
    }
    if exe().exists() && fs::remove_file(exe()).is_err() {
        // Está en marcha (es este mismo proceso): se aparta y Windows lo borra al reiniciar.
        let name = format!("drimitor-{}.old", std::process::id());
        let away = folder(CSIDL_WINDOWS).join("Temp").join(&name);
        let away = if fs::rename(exe(), &away).is_ok() {
            away
        } else {
            let here = dir().join(&name);
            fs::rename(exe(), &here)?;
            here
        };
        delete_on_reboot(&away);
    }
    if fs::remove_dir(dir()).is_err() {
        delete_on_reboot(&dir());
    }
    unsafe { RegDeleteTreeW(HKEY_LOCAL_MACHINE, wide(UNINSTALL_KEY).as_ptr()) };
    Ok(())
}

/// Entrada en «Aplicaciones instaladas» de Windows.
fn register(exe: &Path) -> std::io::Result<()> {
    let set = |name: &str, kind: u32, data: &[u8]| {
        let r = unsafe {
            RegSetKeyValueW(
                HKEY_LOCAL_MACHINE,
                wide(UNINSTALL_KEY).as_ptr(),
                wide(name).as_ptr(),
                kind,
                data.as_ptr().cast(),
                data.len() as u32,
            )
        };
        if r == 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(r as i32)) }
    };
    let text = |name, value: &str| {
        let bytes: Vec<u8> = wide(value).iter().flat_map(|c| c.to_le_bytes()).collect();
        set(name, REG_SZ, &bytes)
    };
    let path = exe.to_string_lossy();
    text("DisplayName", "Drimitor")?;
    text("DisplayVersion", update::CURRENT)?;
    text("Publisher", "Juan Chamorro")?;
    text("DisplayIcon", &path)?;
    text("InstallLocation", &dir().to_string_lossy())?;
    text("UninstallString", &format!("\"{path}\" --uninstall"))?;
    let kb = fs::metadata(exe).map_or(0, |m| m.len() / 1024) as u32;
    set("EstimatedSize", REG_DWORD, &kb.to_le_bytes())?;
    set("NoModify", REG_DWORD, &1u32.to_le_bytes())?;
    set("NoRepair", REG_DWORD, &1u32.to_le_bytes())
}

fn ok(status: std::process::ExitStatus) -> std::io::Result<()> {
    if status.success() { Ok(()) } else { Err(std::io::Error::other("orden fallida")) }
}

/// Crea el .lnk con la API de Windows. Usar PowerShell aquí heredaría, con permisos, las
/// variables de entorno del usuario.
fn shortcut(link: &Path, target: &Path) -> std::io::Result<()> {
    use std::ffi::c_void;
    use windows_sys::Win32::System::Com::*;
    use windows_sys::core::GUID;
    const SHELL_LINK: GUID = GUID::from_u128(0x00021401_0000_0000_c000_000000000046);
    const ISHELL_LINK_W: GUID = GUID::from_u128(0x000214f9_0000_0000_c000_000000000046);
    const IPERSIST_FILE: GUID = GUID::from_u128(0x0000010b_0000_0000_c000_000000000046);
    type Obj = *mut c_void;
    type SetText = unsafe extern "system" fn(Obj, *const u16) -> i32;

    /// Objeto COM que se libera al salir.
    struct Com(Obj);
    impl Com {
        /// Función `slot` de la tabla virtual; `F` debe ser su firma exacta.
        unsafe fn method<F: Copy>(&self, slot: usize) -> F {
            const { assert!(size_of::<F>() == size_of::<Obj>()) };
            unsafe { (*self.0.cast::<*const Obj>()).add(slot).cast::<F>().read() }
        }
    }
    impl Drop for Com {
        fn drop(&mut self) {
            unsafe { self.method::<unsafe extern "system" fn(Obj) -> u32>(2)(self.0) };
        }
    }
    let ok = |hr: i32| if hr >= 0 { Ok(()) } else { Err(std::io::Error::from_raw_os_error(hr)) };
    let text = |p: &Path| wide(&p.to_string_lossy());
    unsafe {
        // Si el hilo ya lo tenía iniciado, sirve igual.
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        let mut p: Obj = null_mut();
        ok(CoCreateInstance(&SHELL_LINK, null_mut(), CLSCTX_INPROC_SERVER, &ISHELL_LINK_W, &mut p))?;
        let shell = Com(p);
        ok(shell.method::<SetText>(20)(shell.0, text(target).as_ptr()))?; // SetPath
        ok(shell.method::<SetText>(9)(shell.0, text(target.parent().unwrap_or(target)).as_ptr()))?; // SetWorkingDirectory
        ok(shell.method::<SetText>(7)(shell.0, wide("Monitor de temperaturas, consumo y FPS").as_ptr()))?; // SetDescription
        let mut p: Obj = null_mut();
        let query: unsafe extern "system" fn(Obj, *const GUID, *mut Obj) -> i32 = shell.method(0);
        ok(query(shell.0, &IPERSIST_FILE, &mut p))?;
        let file = Com(p);
        let save: unsafe extern "system" fn(Obj, *const u16, i32) -> i32 = file.method(6);
        ok(save(file.0, text(link).as_ptr(), 1))
    }
}

fn schtasks(args: &[&str]) -> std::io::Result<()> {
    ok(Command::new(system("schtasks.exe")).args(args).creation_flags(CREATE_NO_WINDOW).status()?)
}

pub fn has_task() -> bool {
    schtasks(&["/Query", "/TN", TASK]).is_ok()
}

fn delete_task() {
    let _ = schtasks(&["/Delete", "/TN", TASK, "/F"]);
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Una tarea programada puede arrancar con permisos sin mostrar el aviso de UAC cada vez.
fn create_task(dir: &Path, exe: &Path) -> std::io::Result<()> {
    let var = |n| std::env::var(n).unwrap_or_default();
    let user = xml_escape(&format!("{}\\{}", var("USERDOMAIN"), var("USERNAME")));
    let exe = xml_escape(&exe.to_string_lossy());
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers><LogonTrigger><UserId>{user}</UserId></LogonTrigger></Triggers>
  <Principals><Principal id="Author"><UserId>{user}</UserId>
    <LogonType>InteractiveToken</LogonType><RunLevel>HighestAvailable</RunLevel></Principal></Principals>
  <Settings>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context="Author"><Exec><Command>"{exe}"</Command><Arguments>--minimized</Arguments></Exec></Actions>
</Task>"#
    );
    let file = dir.join("task.xml");
    let utf16: Vec<u8> =
        [0xFEFF].into_iter().chain(xml.encode_utf16()).flat_map(|c| c.to_le_bytes()).collect();
    fs::write(&file, utf16)?;
    let r = schtasks(&["/Create", "/TN", TASK, "/XML", &file.to_string_lossy(), "/F"]);
    let _ = fs::remove_file(&file);
    r
}

fn install_driver() -> Option<()> {
    // En la carpeta del programa solo puede escribir un administrador.
    let file = dir().join("PawnIO_setup.exe");
    let mut data = vec![];
    let got = net::get(PAWNIO_URL, |b| {
        data.extend_from_slice(b);
        data.len() < 32 << 20
    });
    let valid = got.is_ok() && update::hash(&mut &data[..]).as_deref() == Some(PAWNIO_SHA256);
    if valid && fs::write(&file, &data).is_ok() {
        let _ = Command::new(&file).args(["-install", "-silent"]).status();
    }
    let _ = fs::remove_file(&file);
    has_driver().then_some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_is_created() {
        let link = std::env::temp_dir().join(format!("drimitor-test-{}.lnk", std::process::id()));
        let target = system("notepad.exe");
        shortcut(&link, &target).unwrap();
        let data = fs::read(&link).unwrap();
        fs::remove_file(&link).unwrap();
        let name: Vec<u8> = "notepad.exe".encode_utf16().flat_map(u16::to_le_bytes).collect();
        assert_eq!(&data[..4], [0x4C, 0, 0, 0]);
        assert!(data.windows(name.len()).any(|w| w.eq_ignore_ascii_case(&name)));
    }

    #[test]
    fn xml_is_escaped() {
        assert_eq!(xml_escape(r#"a&<b>""#), "a&amp;&lt;b&gt;&quot;");
    }
}

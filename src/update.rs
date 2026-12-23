//! Busca versiones nuevas en las Releases de GitHub, las descarga y las verifica.

use crate::{Shared, net, wide};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{Read, Write};
use std::hash::{BuildHasher, Hasher};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const DOWNLOADS: &str = "https://github.com/JuanChamorroReyes/drimitor/releases/download/";
const API: &str = "https://api.github.com/repos/JuanChamorroReyes/drimitor/releases/latest";
/// Solo para probar el flujo contra un servidor local: se fija al compilar, nunca en ejecución.
const TEST_API: Option<&str> = option_env!("DRIMITOR_TEST_API");
const MAX_SIZE: u64 = 200 << 20;

#[derive(Clone, PartialEq, Debug)]
pub struct Release {
    pub version: String,
    pub notes: String,
    url: String,
    size: u64,
    sha256: String,
}

#[derive(Clone, Default, PartialEq, Debug)]
pub enum Phase {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Downloading(Release, f32),
    /// El instalador ya está en marcha y cerrará este programa.
    Installing,
    /// Falló la comprobación.
    Error(String),
    /// Falló la descarga; se puede reintentar.
    Failed(Release, String),
}

#[derive(Deserialize)]
struct ApiRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    assets: Vec<ApiAsset>,
}

#[derive(Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    size: u64,
    #[serde(default)]
    digest: Option<String>,
}

fn parse_version(v: &str) -> Option<[u64; 3]> {
    let mut it = v.trim().trim_start_matches('v').split('.').map(|p| p.parse().ok());
    let r = [it.next()??, it.next()??, it.next()??];
    it.next().is_none().then_some(r)
}

/// Devuelve la versión publicada si es más nueva que `current` y se puede verificar.
fn parse_release(json: &[u8], current: &str, prefix: &str) -> Result<Option<Release>, String> {
    let bad = || "GitHub devolvió una respuesta inesperada.".to_string();
    let r: ApiRelease = serde_json::from_slice(json).map_err(|_| bad())?;
    let new = parse_version(&r.tag_name).ok_or_else(bad)?;
    if Some(new) <= parse_version(current) {
        return Ok(None);
    }
    let asset = r
        .assets
        .into_iter()
        .find(|a| a.name.starts_with("Drimitor-Setup") && a.name.ends_with(".exe"))
        .ok_or("La versión nueva todavía no tiene instalador.")?;
    let sha256 = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|d| d.len() == 64 && d.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or("La versión nueva no se puede verificar.")?
        .to_ascii_lowercase();
    let url = &asset.browser_download_url;
    if !url.starts_with(prefix) || url.contains("..") || url.contains('%') || asset.size == 0 || asset.size > MAX_SIZE {
        return Err(bad());
    }
    Ok(Some(Release {
        version: new.map(|n| n.to_string()).join("."),
        notes: r.body.unwrap_or_default().trim().to_string(),
        url: asset.browser_download_url,
        size: asset.size,
        sha256,
    }))
}

fn describe(e: net::Error) -> String {
    match e {
        net::Error::Status(404) => "Todavía no hay versiones publicadas.".into(),
        net::Error::Status(403 | 429) => "GitHub pide esperar un poco. Prueba más tarde.".into(),
        net::Error::Status(s) => format!("GitHub respondió con el error {s}."),
        net::Error::Network(code) => {
            format!("No se pudo conectar con GitHub. Revisa tu conexión (código {code}).")
        }
        net::Error::Aborted => "La descarga no coincide con lo publicado.".into(),
    }
}

fn fetch() -> Result<Option<Release>, String> {
    let mut body = vec![];
    net::get(TEST_API.unwrap_or(API), |b| {
        body.extend_from_slice(b);
        body.len() < 4 << 20
    })
    .map_err(describe)?;
    parse_release(&body, CURRENT, if TEST_API.is_some() { "http://localhost" } else { DOWNLOADS })
}

fn set(shared: &Shared, p: Phase) {
    *shared.update.lock().unwrap() = p;
    if let Some(ctx) = shared.ctx.get() {
        ctx.request_repaint();
    }
}

/// Comprueba en segundo plano. Si no es a petición del usuario, los fallos no se muestran.
pub fn check(shared: &Arc<Shared>, manual: bool) {
    {
        let mut p = shared.update.lock().unwrap();
        if matches!(*p, Phase::Checking | Phase::Downloading(..) | Phase::Installing) {
            return;
        }
        *p = Phase::Checking;
    }
    let shared = shared.clone();
    std::thread::spawn(move || {
        let p = match fetch() {
            Ok(Some(r)) => Phase::Available(r),
            Ok(None) => Phase::UpToDate,
            Err(e) if manual => Phase::Error(e),
            Err(_) => Phase::Idle,
        };
        set(&shared, p);
    });
}

/// Borra los instaladores de actualizaciones anteriores. Uno en marcha está bloqueado.
fn clean_downloads() {
    for e in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        if e.file_name().to_string_lossy().starts_with(DOWNLOAD_PREFIX) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

const DOWNLOAD_PREFIX: &str = "Drimitor-update-";

/// Carpeta nueva con nombre impredecible: falla si alguien la creó antes.
fn download_dir() -> std::io::Result<PathBuf> {
    let random = std::hash::RandomState::new().build_hasher().finish();
    let dir = std::env::temp_dir().join(format!("{DOWNLOAD_PREFIX}{random:016x}"));
    std::fs::create_dir(&dir)?;
    Ok(dir)
}

/// Al abrir y cada 6 horas.
pub fn watch(shared: Arc<Shared>) {
    loop {
        let idle = !matches!(*shared.update.lock().unwrap(), Phase::Available(_) | Phase::Error(_) | Phase::Failed(..));
        if idle && shared.config.lock().unwrap().check_updates {
            check(&shared, false);
        }
        std::thread::sleep(Duration::from_secs(60));
        clean_downloads();
        std::thread::sleep(Duration::from_secs(6 * 3600));
    }
}

fn download(r: &Release, mut progress: impl FnMut(f32)) -> Result<PathBuf, String> {
    const DISK: &str = "No se pudo guardar la descarga en el disco.";
    let dir = download_dir().map_err(|_| DISK)?;
    let path = dir.join(format!("Drimitor-Setup-{}.exe", r.version));
    let mut file = std::fs::File::create_new(&path).map_err(|_| DISK)?;
    let (mut got, mut failed) = (0u64, false);
    net::get(&r.url, |b| {
        got += b.len() as u64;
        failed = file.write_all(b).is_err();
        progress(got as f32 / r.size as f32);
        !failed && got <= r.size
    })
    .map_err(|e| if failed { DISK.into() } else { describe(e) })?;
    Ok(path)
}

/// Impide modificar, borrar o renombrar el archivo mientras no se suelte.
pub fn lock(path: &Path) -> std::io::Result<File> {
    std::fs::OpenOptions::new().read(true).share_mode(FILE_SHARE_READ).open(path)
}

/// Verifica el hash con el archivo bloqueado y lo ejecuta. Devuelve el bloqueo, que debe
/// durar hasta que termine: así no se puede cambiar por otro después de verificarlo.
fn verify_and_run(path: &Path, sha256: &str) -> Result<File, String> {
    let mut f = lock(path).map_err(|_| "No se pudo abrir la descarga.")?;
    if hash(&mut f).as_deref() != Some(sha256) {
        drop(f);
        let _ = std::fs::remove_file(path);
        return Err("La descarga no coincide con lo publicado, así que se descartó.".into());
    }
    std::process::Command::new(path)
        .arg("--update")
        .spawn()
        .map_err(|_| "Windows no permitió abrir el instalador.")?;
    Ok(f)
}

pub fn hash(r: &mut impl Read) -> Option<String> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        match r.read(&mut buf).ok()? {
            0 => break,
            n => h.update(&buf[..n]),
        }
    }
    Some(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub fn install(shared: &Arc<Shared>, r: Release) {
    set(shared, Phase::Downloading(r.clone(), 0.0));
    let shared = shared.clone();
    std::thread::spawn(move || {
        let result = download(&r, |p| set(&shared, Phase::Downloading(r.clone(), p.min(1.0))))
            .and_then(|path| verify_and_run(&path, &r.sha256));
        let (phase, _lock) = match result {
            Ok(lock) => (Phase::Installing, Some(lock)),
            Err(e) => (Phase::Failed(r.clone(), e), None),
        };
        set(&shared, phase);
        // Si se rechazó el permiso, el programa sigue abierto y se puede reintentar.
        if *shared.update.lock().unwrap() == Phase::Installing {
            std::thread::sleep(Duration::from_secs(5));
            while crate::window_exists(&wide(crate::setup::UPDATE_TITLE)) {
                std::thread::sleep(Duration::from_secs(1));
            }
            std::thread::sleep(Duration::from_secs(3));
            set(&shared, Phase::Available(r));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn json(tag: &str, url: &str, digest: &str) -> Vec<u8> {
        format!(
            r#"{{"tag_name":"{tag}","body":"Notas","assets":[{{"name":"Drimitor-Setup-9.exe",
            "browser_download_url":"{url}","size":5,"digest":{digest}}}]}}"#
        )
        .into_bytes()
    }

    #[test]
    fn versions_compare_numerically() {
        assert!(parse_version("v1.10.0") > parse_version("1.9.9"));
        assert_eq!(parse_version("1.2"), None);
        assert_eq!(parse_version("1.2.3-beta"), None);
        assert_eq!(parse_version("1.2.3.4"), None);
    }

    #[test]
    fn only_newer_verifiable_releases_from_our_repo() {
        let url = format!("{DOWNLOADS}v2.0.0/x.exe");
        let sha = format!("\"sha256:{}\"", "a".repeat(64));
        let ok = |tag, url: &str, d: &str| parse_release(&json(tag, url, d), "1.0.0", DOWNLOADS);
        assert_eq!(ok("v2.0.0", &url, &sha).unwrap().unwrap().version, "2.0.0");
        assert_eq!(ok("v1.0.0", &url, &sha), Ok(None));
        assert_eq!(ok("v0.9.0", &url, &sha), Ok(None));
        assert!(ok("v2.0.0", &url, "null").is_err());
        assert!(ok("v2.0.0", "https://evil.example/x.exe", &sha).is_err());
        assert!(ok("v2.0.0", &format!("{DOWNLOADS}../../../otro/x.exe"), &sha).is_err());
        assert!(ok("v2.0.0", &url, &format!("\"sha256:{}\"", "z".repeat(64))).is_err());
        assert!(parse_release(b"<html>", "1.0.0", DOWNLOADS).is_err());
    }

    #[test]
    fn locked_file_cannot_be_swapped() {
        let dir = download_dir().unwrap();
        let (path, other) = (dir.join("a.exe"), dir.join("b.exe"));
        std::fs::write(&path, "bueno").unwrap();
        std::fs::write(&other, "malo").unwrap();
        let held = lock(&path).unwrap();
        assert!(std::fs::write(&path, "malo").is_err());
        assert!(std::fs::rename(&other, &path).is_err());
        assert!(std::fs::rename(&path, dir.join("c.exe")).is_err());
        assert!(std::fs::remove_file(&path).is_err());
        assert!(std::fs::rename(&dir, dir.with_extension("x")).is_err());
        drop(held);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn sha256_matches_known_vector() {
        let h = hash(&mut &b"abc"[..]).unwrap();
        assert_eq!(h, "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}

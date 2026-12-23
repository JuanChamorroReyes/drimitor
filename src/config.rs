//! Preferencias del usuario, guardadas en %APPDATA%\Drimitor\config.json.

use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::PathBuf;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Corner {
    pub const ALL: [(Corner, &'static str); 4] = [
        (Corner::TopLeft, "Arriba izquierda"),
        (Corner::TopRight, "Arriba derecha"),
        (Corner::BottomLeft, "Abajo izquierda"),
        (Corner::BottomRight, "Abajo derecha"),
    ];
}

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub interval_ms: u64,
    pub overlay_enabled: bool,
    /// Si es true, el overlay solo aparece con una app a pantalla completa en primer plano.
    pub only_fullscreen: bool,
    pub corner: Corner,
    pub scale: f32,
    pub opacity: f32,
    pub check_updates: bool,
    pub show_fps: bool,
    pub show_cpu: bool,
    pub show_gpu: bool,
    pub show_vram: bool,
    pub show_ram: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            interval_ms: 1000,
            overlay_enabled: false,
            only_fullscreen: true,
            corner: Corner::TopLeft,
            scale: 1.0,
            opacity: 0.6,
            check_updates: true,
            show_fps: true,
            show_cpu: true,
            show_gpu: true,
            show_vram: true,
            show_ram: true,
        }
    }
}

fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Drimitor").join("config.json"))
}

impl Config {
    pub fn load() -> Self {
        let mut c: Config = path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        c.interval_ms = c.interval_ms.clamp(250, 5000);
        c.scale = c.scale.clamp(0.7, 2.5);
        c.opacity = c.opacity.clamp(0.0, 1.0);
        c
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
            // Puede correr como administrador: no se escribe a través de un enlace.
            if std::fs::symlink_metadata(dir).is_ok_and(|m| m.is_symlink()) {
                return;
            }
        }
        if let Ok(s) = serde_json::to_string_pretty(self) {
            let tmp = p.with_extension("tmp");
            let _ = std::fs::remove_file(&tmp);
            let done = std::fs::File::create_new(&tmp).and_then(|mut f| f.write_all(s.as_bytes()));
            if done.is_ok() {
                let _ = std::fs::rename(&tmp, p);
            }
        }
    }
}

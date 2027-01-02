//! Preferencias del usuario, guardadas en %APPDATA%\Drimitor\config.json.

use crate::layout::{self, Item, Rows};
use crate::pet::{self, Follow};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::io::Write;
use std::path::PathBuf;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub interval_ms: u64,
    pub overlay_enabled: bool,
    /// Si es true, el overlay solo aparece con una app a pantalla completa en primer plano.
    pub only_fullscreen: bool,
    /// Sitio en la pantalla: 0 es arriba o a la izquierda y 1, abajo o a la derecha.
    pub pos: [f32; 2],
    pub scale: f32,
    pub opacity: f32,
    pub check_updates: bool,
    /// Modo claro en la ventana; el overlay no cambia.
    pub light: bool,
    /// Al cerrar la ventana, seguir junto al reloj en lugar de terminar.
    pub tray: bool,
    /// Ya se explicó dónde queda el programa al cerrarlo.
    pub tray_hint: bool,
    /// Última versión cuyas novedades se vieron; vacía si es anterior a la 1.3.0.
    pub seen: String,
    /// Animación del usuario junto al overlay.
    pub pet: bool,
    pub pet_pos: [f32; 2],
    pub pet_size: f32,
    pub pet_follow: Follow,
    /// Datos del overlay, fila por fila.
    pub rows: Rows,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            interval_ms: 1000,
            overlay_enabled: false,
            only_fullscreen: true,
            pos: [0.0, 0.0],
            scale: 1.0,
            opacity: 0.6,
            check_updates: true,
            light: false,
            tray: true,
            tray_hint: false,
            seen: crate::update::CURRENT.into(),
            pet: false,
            pet_pos: [1.0, 1.0],
            pet_size: 110.0,
            pet_follow: Follow::default(),
            rows: layout::preset(0),
        }
    }
}

pub fn dir() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Drimitor"))
}

/// Escribe un archivo en la carpeta de datos, entero o nada.
pub fn write(name: &str, bytes: &[u8]) -> bool {
    let Some(dir) = dir() else { return false };
    let _ = std::fs::create_dir_all(&dir);
    // Puede correr como administrador: no se escribe a través de un enlace.
    if std::fs::symlink_metadata(&dir).is_ok_and(|m| m.is_symlink()) {
        return false;
    }
    let tmp = dir.join(name).with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let done = std::fs::File::create_new(&tmp).and_then(|mut f| f.write_all(bytes));
    done.is_ok() && std::fs::rename(&tmp, dir.join(name)).is_ok()
}

/// Adapta configuraciones de la 1.0.0 (esquina y filas fijas) y descarta datos que
/// esta versión no conozca, sin perder el resto de las preferencias.
fn upgrade(v: &mut Value) {
    let Some(o) = v.as_object_mut() else { return };
    let before_clock = !o.contains_key("seen");
    o.entry("seen").or_insert("".into());
    if !o.contains_key("pos") && let Some(corner) = o.get("corner").and_then(Value::as_str) {
        let x = corner.ends_with("Right") as u8;
        let y = corner.starts_with("Bottom") as u8;
        o.insert("pos".into(), serde_json::json!([x, y]));
    }
    let mut rows: Rows = match o.get("rows").and_then(Value::as_array) {
        Some(rows) => {
            let item = |i: &Value| serde_json::from_value::<Item>(i.clone()).ok();
            rows.iter().filter_map(Value::as_array).map(|r| r.iter().filter_map(item).collect()).collect()
        }
        None => {
            let hidden = |g: &str| o.get(&format!("show_{}", g.to_lowercase())) == Some(&Value::Bool(false));
            layout::preset(0).into_iter().filter(|r| !hidden(r[0].group())).collect()
        }
    };
    // Quien usaba un diseño listo recibe su versión con la hora; los propios no se tocan.
    if before_clock {
        let bare = |r: Rows| -> Rows {
            let plain = |r: Vec<Item>| r.into_iter().filter(|i| i.group() != "HORA").collect::<Vec<_>>();
            r.into_iter().map(plain).filter(|r| !r.is_empty()).collect()
        };
        if let Some(new) = (0..layout::PRESETS.len()).map(layout::preset).find(|p| bare(p.clone()) == rows) {
            rows = new;
        }
    }
    o.insert("rows".into(), serde_json::json!(rows));
}

impl Config {
    fn parse(s: &str) -> Option<Self> {
        let mut v = serde_json::from_str(s).ok()?;
        upgrade(&mut v);
        serde_json::from_value(v).ok()
    }

    pub fn load() -> Self {
        let mut c: Config = dir()
            .and_then(|d| std::fs::read_to_string(d.join("config.json")).ok())
            .and_then(|s| Self::parse(&s))
            .unwrap_or_default();
        c.interval_ms = c.interval_ms.clamp(250, 5000);
        c.scale = c.scale.clamp(0.7, 2.5);
        c.opacity = c.opacity.clamp(0.0, 1.0);
        c.pos = c.pos.map(|p| p.clamp(0.0, 1.0));
        c.pet_pos = c.pet_pos.map(|p| p.clamp(0.0, 1.0));
        c.pet_size = c.pet_size.clamp(*pet::SIZES.start(), *pet::SIZES.end());
        layout::tidy(&mut c.rows);
        c
    }

    pub fn save(&self) {
        if let Ok(s) = serde_json::to_string_pretty(self) {
            write("config.json", s.as_bytes());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrades_old_settings() {
        let c = Config::parse(r#"{"corner":"BottomRight","scale":1.5,"show_ram":false,"show_fps":false}"#).unwrap();
        assert_eq!((c.pos, c.scale), ([1.0, 1.0], 1.5));
        assert_eq!(c.rows.iter().map(|r| r[0].group()).collect::<Vec<_>>(), ["CPU", "GPU", "VRAM", "HORA"]);
        assert_eq!(Config::parse("{}").unwrap(), Config { seen: String::new(), ..Default::default() });
    }

    #[test]
    fn ready_made_layouts_get_the_clock_once() {
        let old = r#"{"rows":[["Fps"],["CpuUsage","CpuTemp"],["GpuUsage","GpuTemp"]]}"#;
        let mut c = Config::parse(old).unwrap();
        assert_eq!(c.rows, layout::preset(1));
        // Si después se quita, no vuelve.
        c.rows.pop();
        assert_eq!(Config::parse(&serde_json::to_string(&c).unwrap()).unwrap(), c);
        let own = Config::parse(r#"{"rows":[["GpuTemp","Fps"]]}"#).unwrap();
        assert_eq!(own.rows, [[Item::GpuTemp, Item::Fps]]);
    }

    #[test]
    fn unknown_items_do_not_lose_the_rest() {
        let c = Config::parse(r#"{"scale":2.0,"rows":[["Fps","Futuro"],7,["CpuTemp"]]}"#).unwrap();
        assert_eq!((c.scale, c.rows), (2.0, vec![vec![Item::Fps], vec![Item::CpuTemp]]));
        let c = Config { rows: vec![], pos: [0.25, 1.0], ..Default::default() };
        assert_eq!(Config::parse(&serde_json::to_string(&c).unwrap()).unwrap(), c);
    }
}

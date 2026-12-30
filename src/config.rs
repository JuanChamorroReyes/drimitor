//! Preferencias del usuario, guardadas en %APPDATA%\Drimitor\config.json.

use crate::layout::{self, Item, Rows};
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
            rows: layout::preset(0),
        }
    }
}

fn path() -> Option<PathBuf> {
    Some(PathBuf::from(std::env::var_os("APPDATA")?).join("Drimitor").join("config.json"))
}

/// Adapta configuraciones de la 1.0.0 (esquina y filas fijas) y descarta datos que
/// esta versión no conozca, sin perder el resto de las preferencias.
fn upgrade(v: &mut Value) {
    let Some(o) = v.as_object_mut() else { return };
    if !o.contains_key("pos") && let Some(corner) = o.get("corner").and_then(Value::as_str) {
        let x = corner.ends_with("Right") as u8;
        let y = corner.starts_with("Bottom") as u8;
        o.insert("pos".into(), serde_json::json!([x, y]));
    }
    let rows: Rows = match o.get("rows").and_then(Value::as_array) {
        Some(rows) => {
            let item = |i: &Value| serde_json::from_value::<Item>(i.clone()).ok();
            rows.iter().filter_map(Value::as_array).map(|r| r.iter().filter_map(item).collect()).collect()
        }
        None => {
            let hidden = |g: &str| o.get(&format!("show_{}", g.to_lowercase())) == Some(&Value::Bool(false));
            layout::preset(0).into_iter().filter(|r| !hidden(r[0].group())).collect()
        }
    };
    o.insert("rows".into(), serde_json::json!(rows));
}

impl Config {
    fn parse(s: &str) -> Option<Self> {
        let mut v = serde_json::from_str(s).ok()?;
        upgrade(&mut v);
        serde_json::from_value(v).ok()
    }

    pub fn load() -> Self {
        let mut c: Config = path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| Self::parse(&s))
            .unwrap_or_default();
        c.interval_ms = c.interval_ms.clamp(250, 5000);
        c.scale = c.scale.clamp(0.7, 2.5);
        c.opacity = c.opacity.clamp(0.0, 1.0);
        c.pos = c.pos.map(|p| p.clamp(0.0, 1.0));
        layout::tidy(&mut c.rows);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrades_old_settings() {
        let c = Config::parse(r#"{"corner":"BottomRight","scale":1.5,"show_ram":false,"show_fps":false}"#).unwrap();
        assert_eq!((c.pos, c.scale), ([1.0, 1.0], 1.5));
        assert_eq!(c.rows.iter().map(|r| r[0].group()).collect::<Vec<_>>(), ["CPU", "GPU", "VRAM"]);
        assert_eq!(Config::parse("{}").unwrap(), Config::default());
    }

    #[test]
    fn unknown_items_do_not_lose_the_rest() {
        let c = Config::parse(r#"{"scale":2.0,"rows":[["Fps","Futuro"],7,["CpuTemp"]]}"#).unwrap();
        assert_eq!((c.scale, c.rows), (2.0, vec![vec![Item::Fps], vec![Item::CpuTemp]]));
        let c = Config { rows: vec![], pos: [0.25, 1.0], ..Default::default() };
        assert_eq!(Config::parse(&serde_json::to_string(&c).unwrap()).unwrap(), c);
    }
}

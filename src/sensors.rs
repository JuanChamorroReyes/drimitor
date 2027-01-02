//! Lectura de sensores: PDH (CPU, consumo, disco, red), NVML (GPU) y PawnIO (temperatura CPU).

use crate::pawnio::{IntelMsr, RamTemps, Status};
use crate::{Shared, fps, wide};
use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use std::collections::VecDeque;
use std::ptr::{null, null_mut};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows_sys::Win32::System::Performance::*;
use windows_sys::Win32::System::Registry::*;
use windows_sys::Win32::System::SystemInformation::*;

/// Ventana de historial que muestran las gráficas.
pub const HISTORY: Duration = Duration::from_secs(300);
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

#[derive(Clone, Default)]
pub struct Core {
    pub usage: f64,
    pub temp: Option<f64>,
}

#[derive(Clone, Default)]
pub struct Gpu {
    pub usage: Option<f64>,
    pub temp: Option<f64>,
    pub power: Option<f64>,
    pub power_limit: Option<f64>,
    pub core_mhz: Option<f64>,
    pub mem_mhz: Option<f64>,
    pub fan: Option<f64>,
    pub vram_used: Option<f64>,
    pub vram_total: Option<f64>,
}

#[derive(Clone, Default)]
pub struct Sample {
    pub cpu_usage: Option<f64>,
    pub cpu_temp: Option<f64>,
    pub cpu_power: Option<f64>,
    /// Frecuencia efectiva del núcleo más rápido.
    pub cpu_mhz: Option<f64>,
    pub throttling: bool,
    pub cores: Vec<Core>,
    pub gpu: Gpu,
    pub ram_used: f64,
    pub ram_total: f64,
    /// Una por módulo.
    pub ram_temps: Vec<f64>,
    /// De la aplicación en primer plano.
    pub fps: Option<f64>,
    /// Tiempo desde que se abrió el juego; lo completa el overlay.
    pub played: Option<Duration>,
    pub commit_used: f64,
    pub commit_total: f64,
    pub disk_read: Option<f64>,
    pub disk_write: Option<f64>,
    pub net_down: Option<f64>,
    pub net_up: Option<f64>,
}

impl Sample {
    pub fn ram_pct(&self) -> f64 {
        if self.ram_total > 0.0 { self.ram_used / self.ram_total * 100.0 } else { 0.0 }
    }

    pub fn ram_temp(&self) -> Option<f64> {
        self.ram_temps.iter().copied().reduce(f64::max)
    }

    /// Todas las lecturas en forma de tabla: (grupo, nombre, valor, unidad).
    pub fn rows(&self) -> Vec<(&'static str, String, Option<f64>, &'static str)> {
        let g = &self.gpu;
        let mut r = vec![
            ("CPU", "Uso".into(), self.cpu_usage, "%"),
            ("CPU", "Temperatura".into(), self.cpu_temp, "°C"),
            ("CPU", "Consumo".into(), self.cpu_power, "W"),
            ("CPU", "Frecuencia máx.".into(), self.cpu_mhz, "MHz"),
            ("GPU", "Uso".into(), g.usage, "%"),
            ("GPU", "Temperatura".into(), g.temp, "°C"),
            ("GPU", "Consumo".into(), g.power, "W"),
            ("GPU", "Frecuencia".into(), g.core_mhz, "MHz"),
            ("GPU", "Frecuencia VRAM".into(), g.mem_mhz, "MHz"),
            ("GPU", "Ventilador".into(), g.fan, "%"),
            ("GPU", "VRAM usada".into(), g.vram_used, "GB"),
            ("GPU", "FPS (primer plano)".into(), self.fps, "FPS"),
            ("RAM", "Temperatura".into(), self.ram_temp(), "°C"),
            ("RAM", "Usada".into(), Some(self.ram_used), "GB"),
            ("RAM", "Asignada (commit)".into(), Some(self.commit_used), "GB"),
            ("Disco", "Lectura".into(), self.disk_read, "MB/s"),
            ("Disco", "Escritura".into(), self.disk_write, "MB/s"),
            ("Red", "Descarga".into(), self.net_down, "Mb/s"),
            ("Red", "Subida".into(), self.net_up, "Mb/s"),
        ];
        for (i, c) in self.cores.iter().enumerate() {
            r.push(("Hilos", format!("Hilo {i} · uso"), Some(c.usage), "%"));
            r.push(("Hilos", format!("Hilo {i} · temperatura"), c.temp, "°C"));
        }
        r
    }
}

/// Datos que no cambian mientras corre el programa.
#[derive(Clone, Default)]
pub struct Info {
    pub cpu: String,
    pub gpu: String,
    pub ram: String,
}

#[derive(Default)]
pub struct State {
    pub seq: u64,
    pub now: Sample,
    pub history: VecDeque<(Instant, Sample)>,
    /// (mín, máx) de cada fila de `Sample::rows`.
    pub extremes: Vec<Option<(f64, f64)>>,
    pub info: Info,
    pub temp_status: Status,
}

impl State {
    fn push(&mut self, s: Sample) {
        let rows = s.rows();
        self.extremes.resize(rows.len(), None);
        for (e, row) in self.extremes.iter_mut().zip(&rows) {
            if let Some(v) = row.2 {
                let (lo, hi) = e.unwrap_or((v, v));
                *e = Some((lo.min(v), hi.max(v)));
            }
        }
        let t = Instant::now();
        while self.history.front().is_some_and(|(t0, _)| t - *t0 > HISTORY) {
            self.history.pop_front();
        }
        self.history.push_back((t, s.clone()));
        self.now = s;
        self.seq += 1;
    }
}

// ---------------------------------------------------------------- PDH

struct Pdh {
    query: PDH_HQUERY,
}

impl Pdh {
    fn new() -> Self {
        let mut query = null_mut();
        unsafe { PdhOpenQueryW(null(), 0, &mut query) };
        Self { query }
    }

    /// Nombres en inglés: funcionan sea cual sea el idioma de Windows.
    fn add(&self, path: &str) -> Option<PDH_HCOUNTER> {
        let mut c = null_mut();
        let r = unsafe { PdhAddEnglishCounterW(self.query, wide(path).as_ptr(), 0, &mut c) };
        (r == 0).then_some(c)
    }

    fn read(&self, counter: Option<PDH_HCOUNTER>) -> Vec<(String, f64)> {
        let Some(counter) = counter else { return vec![] };
        let fmt = PDH_FMT_DOUBLE | PDH_FMT_NOCAP100;
        unsafe {
            let (mut bytes, mut count) = (0u32, 0u32);
            PdhGetFormattedCounterArrayW(counter, fmt, &mut bytes, &mut count, null_mut());
            if bytes == 0 {
                return vec![];
            }
            // u64 para garantizar la alineación de la estructura.
            let mut buf = vec![0u64; (bytes as usize).div_ceil(8)];
            let items = buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            if PdhGetFormattedCounterArrayW(counter, fmt, &mut bytes, &mut count, items) != 0 {
                return vec![];
            }
            std::slice::from_raw_parts(items, count as usize)
                .iter()
                .filter(|i| i.FmtValue.CStatus <= PDH_CSTATUS_NEW_DATA)
                .map(|i| (from_wide(i.szName), i.FmtValue.Anonymous.doubleValue))
                .collect()
        }
    }
}

const PDH_FMT_NOCAP100: u32 = 0x8000;

unsafe fn from_wide(p: *const u16) -> String {
    unsafe {
        let len = (0..).take_while(|&i| *p.add(i) != 0).count();
        String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
    }
}

/// Instancias "grupo,índice" ordenadas; descarta los totales.
fn per_core(items: Vec<(String, f64)>) -> Vec<f64> {
    let mut v: Vec<((u32, u32), f64)> = items
        .into_iter()
        .filter_map(|(n, x)| {
            let (g, i) = n.split_once(',')?;
            Some(((g.parse().ok()?, i.parse().ok()?), x))
        })
        .collect();
    v.sort_by_key(|e| e.0);
    v.into_iter().map(|e| e.1).collect()
}

fn busiest(items: Vec<(String, f64)>) -> Option<f64> {
    items.into_iter().map(|e| e.1).reduce(f64::max)
}

// ---------------------------------------------------------------- Información estática

fn cpu_name() -> String {
    let mut buf = [0u16; 128];
    let mut size = size_of_val(&buf) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0").as_ptr(),
            wide("ProcessorNameString").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    if r != 0 {
        return "CPU".into();
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    String::from_utf16_lossy(&buf[..len]).replace("(R)", "").replace("(TM)", "").trim().into()
}

fn smbios() -> Vec<u8> {
    unsafe {
        let sig = u32::from_be_bytes(*b"RSMB");
        let n = GetSystemFirmwareTable(sig, 0, null_mut(), 0);
        let mut buf = vec![0u8; n as usize];
        let got = GetSystemFirmwareTable(sig, 0, buf.as_mut_ptr(), n);
        buf.truncate(got as usize);
        buf
    }
}

/// Resume los módulos de memoria (estructuras tipo 17 de SMBIOS).
fn ram_description(raw: &[u8]) -> String {
    let mut data = raw.get(8..).unwrap_or(&[]);
    let mut modules: Vec<(u64, &str, u16, String)> = vec![];
    while data.len() >= 4 && data[1] >= 4 && data.len() >= data[1] as usize {
        let (head, rest) = data.split_at(data[1] as usize);
        // Tras la estructura van sus cadenas; el bloque acaba en doble cero.
        let end = rest.windows(2).position(|w| w == [0, 0]).unwrap_or(rest.len());
        if head[0] == 17 && head.len() >= 0x1B {
            let u16_at = |o: usize| head.get(o..o + 2).map_or(0, |b| u16::from_le_bytes([b[0], b[1]]));
            let mb = match u16_at(0x0C) {
                0 | 0xFFFF => 0,
                0x7FFF if head.len() >= 0x20 => {
                    u32::from_le_bytes([head[0x1C], head[0x1D], head[0x1E], head[0x1F]]) as u64
                }
                s if s & 0x8000 != 0 => (s & 0x7FFF) as u64 / 1024,
                s => s as u64,
            };
            if mb > 0 {
                let kind = match head[0x12] {
                    0x18 => "DDR3",
                    0x1A => "DDR4",
                    0x22 => "DDR5",
                    0x1E => "LPDDR4",
                    0x23 => "LPDDR5",
                    _ => "RAM",
                };
                let speed = match u16_at(0x20) {
                    0 => u16_at(0x15),
                    s => s,
                };
                let maker = (head[0x17] as usize)
                    .checked_sub(1)
                    .and_then(|i| rest[..end].split(|&b| b == 0).nth(i))
                    .map(|b| String::from_utf8_lossy(b).trim().to_string())
                    .unwrap_or_default();
                modules.push((mb, kind, speed, maker));
            }
        }
        data = rest.get(end + 2..).unwrap_or(&[]);
    }
    let Some((mb, kind, speed, maker)) = modules.first() else { return "Memoria".into() };
    if modules.iter().all(|m| m.0 == *mb) {
        format!("{} × {} GB {kind}-{speed} {maker}", modules.len(), mb / 1024).trim().into()
    } else {
        let total: u64 = modules.iter().map(|m| m.0).sum();
        format!("{} GB {kind}-{speed} {maker}", total / 1024).trim().into()
    }
}

// ---------------------------------------------------------------- Lector

pub struct Reader {
    pdh: Pdh,
    usage: Option<PDH_HCOUNTER>,
    perf: Option<PDH_HCOUNTER>,
    freq: Option<PDH_HCOUNTER>,
    energy: Option<PDH_HCOUNTER>,
    disk_r: Option<PDH_HCOUNTER>,
    disk_w: Option<PDH_HCOUNTER>,
    net_d: Option<PDH_HCOUNTER>,
    net_u: Option<PDH_HCOUNTER>,
    nvml: Option<Nvml>,
    msr: Result<IntelMsr, Status>,
    msr_retry: Instant,
    ram: Option<RamTemps>,
    ram_last: (Option<Instant>, Vec<f64>),
}

impl Reader {
    pub fn new() -> Self {
        let pdh = Pdh::new();
        let msr = IntelMsr::open();
        let ram = msr.is_ok().then(RamTemps::open).flatten();
        let r = Self {
            // "Utility" es la métrica que usa el Administrador de tareas.
            usage: pdh.add(r"\Processor Information(*)\% Processor Utility"),
            perf: pdh.add(r"\Processor Information(*)\% Processor Performance"),
            freq: pdh.add(r"\Processor Information(*)\Processor Frequency"),
            energy: pdh.add(r"\Energy Meter(*)\Power"),
            disk_r: pdh.add(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec"),
            disk_w: pdh.add(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec"),
            net_d: pdh.add(r"\Network Interface(*)\Bytes Received/sec"),
            net_u: pdh.add(r"\Network Interface(*)\Bytes Sent/sec"),
            nvml: Nvml::builder().lib_path(crate::install::system("nvml.dll").as_os_str()).init().ok(),
            msr,
            ram,
            ram_last: (None, vec![]),
            msr_retry: Instant::now(),
            pdh,
        };
        // Los contadores de tasa necesitan una muestra previa.
        unsafe { PdhCollectQueryData(r.pdh.query) };
        r
    }

    pub fn info(&self) -> Info {
        let gpu = self.nvml.as_ref().and_then(|n| n.device_by_index(0).ok()?.name().ok());
        Info {
            cpu: cpu_name(),
            gpu: gpu.unwrap_or_else(|| "Sin GPU NVIDIA detectada".into()),
            ram: ram_description(&smbios()),
        }
    }

    pub fn temp_status(&self) -> Status {
        match &self.msr {
            Ok(_) => Status::Ok,
            Err(e) => e.clone(),
        }
    }

    pub fn sample(&mut self) -> Sample {
        unsafe { PdhCollectQueryData(self.pdh.query) };
        let p = &self.pdh;
        let one = |c| p.read(c).first().map(|e| e.1);
        let usage = p.read(self.usage);
        let mut s = Sample {
            cpu_usage: usage.iter().find(|e| e.0 == "_Total").map(|e| e.1.min(100.0)),
            disk_read: one(self.disk_r).map(|v| v / 1e6),
            disk_write: one(self.disk_w).map(|v| v / 1e6),
            // Solo la interfaz más activa: sumar contaría doble VPN y adaptadores virtuales.
            net_down: busiest(p.read(self.net_d)).map(|v| v * 8.0 / 1e6),
            net_up: busiest(p.read(self.net_u)).map(|v| v * 8.0 / 1e6),
            // RAPL en milivatios; _PKG es el procesador completo.
            cpu_power: p
                .read(self.energy)
                .into_iter()
                .filter(|e| e.0.ends_with("_PKG"))
                .map(|e| e.1 / 1000.0)
                .reduce(|a, b| a + b),
            cores: per_core(usage)
                .into_iter()
                .map(|u| Core { usage: u.min(100.0), temp: None })
                .collect(),
            ..Default::default()
        };
        // Frecuencia real = base × rendimiento relativo.
        s.cpu_mhz = per_core(p.read(self.freq))
            .into_iter()
            .zip(per_core(p.read(self.perf)))
            .map(|(f, pct)| f * pct / 100.0)
            .reduce(f64::max);

        unsafe {
            let mut m: MEMORYSTATUSEX = std::mem::zeroed();
            m.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
            GlobalMemoryStatusEx(&mut m);
            s.ram_total = m.ullTotalPhys as f64 / GIB;
            s.ram_used = (m.ullTotalPhys - m.ullAvailPhys) as f64 / GIB;
            s.commit_total = m.ullTotalPageFile as f64 / GIB;
            s.commit_used = (m.ullTotalPageFile - m.ullAvailPageFile) as f64 / GIB;
        }

        // Reintento periódico: detecta PawnIO aunque se instale con la app abierta.
        if self.msr.is_err() && self.msr_retry.elapsed() > Duration::from_secs(5) {
            self.msr = IntelMsr::open();
            self.msr_retry = Instant::now();
            self.ram = self.msr.is_ok().then(RamTemps::open).flatten();
        }
        if let Ok(msr) = &self.msr {
            let t = msr.temps(s.cores.len());
            s.cpu_temp = t.package;
            s.throttling = t.throttling;
            for (c, temp) in s.cores.iter_mut().zip(t.cores) {
                c.temp = temp;
            }
        }
        // Cambia despacio y el bus es compartido: basta con leerla cada pocos segundos.
        if let Some(ram) = &self.ram
            && self.ram_last.0.is_none_or(|t| t.elapsed() > Duration::from_secs(3))
        {
            self.ram_last = (Some(Instant::now()), ram.read());
        }
        s.ram_temps = self.ram_last.1.clone();
        s.fps = fps::foreground();
        if let Some(d) = self.nvml.as_ref().and_then(|n| n.device_by_index(0).ok()) {
            let mem = d.memory_info().ok();
            s.gpu = Gpu {
                usage: d.utilization_rates().ok().map(|u| u.gpu as f64),
                temp: d.temperature(TemperatureSensor::Gpu).ok().map(f64::from),
                power: d.power_usage().ok().map(|v| v as f64 / 1000.0),
                power_limit: d.enforced_power_limit().ok().map(|v| v as f64 / 1000.0),
                core_mhz: d.clock_info(Clock::Graphics).ok().map(f64::from),
                mem_mhz: d.clock_info(Clock::Memory).ok().map(f64::from),
                fan: d.fan_speed(0).ok().map(f64::from),
                vram_used: mem.as_ref().map(|m| m.used as f64 / GIB),
                vram_total: mem.as_ref().map(|m| m.total as f64 / GIB),
            };
        }
        s
    }
}

pub fn run(shared: Arc<Shared>) {
    let mut reader = Reader::new();
    shared.state.lock().unwrap().info = reader.info();
    loop {
        let ms = shared.config.lock().unwrap().interval_ms;
        std::thread::sleep(Duration::from_millis(ms));
        let s = reader.sample();
        {
            let mut st = shared.state.lock().unwrap();
            st.temp_status = reader.temp_status();
            st.push(s);
        }
        if let Some(ctx) = shared.ctx.get() {
            ctx.request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cores_sort_numerically_and_skip_totals() {
        let v = ["0,10", "0,2", "_Total", "0,_Total", "0,0"];
        let items = v.iter().enumerate().map(|(i, n)| (n.to_string(), i as f64)).collect();
        assert_eq!(per_core(items), vec![4.0, 1.0, 0.0]);
    }

    #[test]
    fn extremes_ignore_missing_readings() {
        let mut st = State::default();
        for t in [Some(50.0), None, Some(70.0), Some(60.0)] {
            st.push(Sample { cpu_temp: t, ..Default::default() });
        }
        assert_eq!(st.extremes[1], Some((50.0, 70.0)));
    }

    #[test]
    fn smbios_module_is_parsed_and_garbage_is_safe() {
        let mut t = vec![0u8; 8];
        let mut h = vec![0u8; 0x22];
        h[0] = 17;
        h[1] = 0x22;
        h[0x0C..0x0E].copy_from_slice(&16384u16.to_le_bytes());
        h[0x12] = 0x22;
        h[0x17] = 1;
        h[0x20..0x22].copy_from_slice(&5200u16.to_le_bytes());
        t.extend(h);
        t.extend(b"Corsair\0\0");
        assert_eq!(ram_description(&t), "1 × 16 GB DDR5-5200 Corsair");
        assert_eq!(ram_description(&[]), "Memoria");
        for n in 0..t.len() {
            ram_description(&t[..n]);
        }
    }
}

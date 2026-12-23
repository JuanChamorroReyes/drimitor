//! FPS por proceso a partir de los eventos ETW de "Present", como hace PresentMon.
//! No toca el proceso del juego. Crear la sesión ETW requiere administrador.

use crate::wide;
use std::collections::{BTreeMap, VecDeque};
use std::ptr::{null, null_mut};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::FILETIME;
use windows_sys::Win32::System::Diagnostics::Etw::*;
use windows_sys::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
use windows_sys::core::GUID;

const SESSION: &str = "Drimitor-FPS";
/// Las marcas de tiempo ETW van en unidades de 100 ns.
const SECOND: i64 = 10_000_000;

struct Source {
    provider: GUID,
    keyword: u64,
    ids: &'static [u16],
}

/// En orden de preferencia: el evento del kernel cubre también Vulkan y OpenGL.
const SOURCES: [Source; 3] = [
    // Microsoft-Windows-DXGI: Present y PresentMultiplaneOverlay
    Source {
        provider: GUID::from_u128(0xca11c036_0102_4a2d_a6ad_f03cfed5d3c9),
        keyword: 0,
        ids: &[42, 55],
    },
    // Microsoft-Windows-D3D9: Present
    Source {
        provider: GUID::from_u128(0x783aca0a_790e_4d7f_8451_aa850511c6b9),
        keyword: 0,
        ids: &[1],
    },
    // Microsoft-Windows-DxgKrnl: Present_Info
    Source {
        provider: GUID::from_u128(0x802ec45a_1e99_4b83_9920_87c98277ba9d),
        keyword: 0x800_0000,
        ids: &[184],
    },
];

type Presents = [VecDeque<i64>; SOURCES.len()];
static PRESENTS: Mutex<BTreeMap<u32, Presents>> = Mutex::new(BTreeMap::new());

fn same(a: &GUID, b: &GUID) -> bool {
    a.data1 == b.data1 && a.data2 == b.data2 && a.data3 == b.data3 && a.data4 == b.data4
}

unsafe extern "system" fn on_event(rec: *mut EVENT_RECORD) {
    unsafe {
        let r = &*rec;
        let h = &r.EventHeader;
        let id = h.EventDescriptor.Id;
        let Some(i) =
            SOURCES.iter().position(|s| same(&s.provider, &h.ProviderId) && s.ids.contains(&id))
        else {
            return;
        };
        // DXGI_PRESENT_TEST (bit 0 de Flags, tras el puntero al swap chain) no muestra ningún frame.
        if i == 0 && r.UserDataLength >= 12 {
            let flags = r.UserData.cast::<u8>().add(8).cast::<u32>().read_unaligned();
            if flags & 1 != 0 {
                return;
            }
        }
        let mut map = PRESENTS.lock().unwrap();
        let q = &mut map.entry(h.ProcessId).or_default()[i];
        q.push_back(h.TimeStamp);
        while q.front().is_some_and(|t| h.TimeStamp - t > SECOND) {
            q.pop_front();
        }
    }
}

/// Media del último segundo recibido; None si ya no llegan frames.
fn rate(times: &VecDeque<i64>, now: i64) -> Option<f64> {
    let (first, last) = (*times.front()?, *times.back()?);
    // ETW entrega los eventos con hasta ~1 s de retraso.
    if now - last > 5 * SECOND / 2 || last <= first {
        return None;
    }
    Some((times.len() - 1) as f64 * SECOND as f64 / (last - first) as f64)
}

/// FPS de la aplicación en primer plano.
pub fn foreground() -> Option<f64> {
    let mut pid = 0;
    let mut ft = FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 };
    unsafe {
        GetWindowThreadProcessId(GetForegroundWindow(), &mut pid);
        GetSystemTimeAsFileTime(&mut ft);
    }
    let now = (ft.dwHighDateTime as i64) << 32 | ft.dwLowDateTime as i64;
    let mut map = PRESENTS.lock().unwrap();
    map.retain(|_, p| p.iter().any(|q| q.back().is_some_and(|t| now - t < 5 * SECOND)));
    if pid == std::process::id() {
        return None;
    }
    map.get(&pid)?.iter().find_map(|q| rate(q, now))
}

/// EVENT_TRACE_PROPERTIES debe ir seguida del espacio para el nombre de la sesión.
fn properties() -> Vec<u64> {
    let size = size_of::<EVENT_TRACE_PROPERTIES>() + 256;
    let mut buf = vec![0u64; size.div_ceil(8)];
    let p = unsafe { &mut *buf.as_mut_ptr().cast::<EVENT_TRACE_PROPERTIES>() };
    p.Wnode.BufferSize = size as u32;
    p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
    p.Wnode.ClientContext = 1; // QueryPerformanceCounter
    p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
    p.FlushTimer = 1;
    p.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
    buf
}

/// Las sesiones ETW sobreviven al proceso: hay que cerrarlas al salir.
pub fn stop() {
    let none = CONTROLTRACE_HANDLE { Value: 0 };
    let mut p = properties();
    unsafe {
        ControlTraceW(none, wide(SESSION).as_ptr(), p.as_mut_ptr().cast(), EVENT_TRACE_CONTROL_STOP)
    };
}

/// Pide al proveedor solo los eventos indicados, para que el coste sea mínimo.
unsafe fn enable(session: CONTROLTRACE_HANDLE, s: &Source) {
    // EVENT_FILTER_EVENT_ID: FilterIn u8, Reserved u8, Count u16, Events[u16]
    let mut filter = vec![1u16, s.ids.len() as u16];
    filter.extend(s.ids);
    let mut desc = EVENT_FILTER_DESCRIPTOR {
        Ptr: filter.as_ptr() as u64,
        Size: (filter.len() * 2) as u32,
        Type: EVENT_FILTER_TYPE_EVENT_ID,
    };
    unsafe {
        let mut params: ENABLE_TRACE_PARAMETERS = std::mem::zeroed();
        params.Version = ENABLE_TRACE_PARAMETERS_VERSION_2;
        params.EnableFilterDesc = &mut desc;
        params.FilterDescCount = 1;
        EnableTraceEx2(
            session,
            &s.provider,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER,
            TRACE_LEVEL_INFORMATION as u8,
            s.keyword,
            0,
            0,
            &params,
        );
    }
}

/// Bloquea el hilo procesando eventos hasta que se llame a `stop`.
pub fn run() {
    stop(); // Restos de un cierre forzado anterior.
    let name = wide(SESSION);
    let mut props = properties();
    unsafe {
        let mut session = CONTROLTRACE_HANDLE { Value: 0 };
        if StartTraceW(&mut session, name.as_ptr(), props.as_mut_ptr().cast()) != 0 {
            return;
        }
        for s in &SOURCES {
            enable(session, s);
        }
        let mut log: EVENT_TRACE_LOGFILEW = std::mem::zeroed();
        log.LoggerName = name.as_ptr().cast_mut();
        log.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        log.Anonymous2.EventRecordCallback = Some(on_event);
        log.Context = null_mut();
        let trace = OpenTraceW(&mut log);
        if trace.Value == u64::MAX {
            stop();
            return;
        }
        ProcessTrace(&trace, 1, null(), null());
        CloseTrace(trace);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rate_measures_intervals_and_expires() {
        let q: VecDeque<i64> = (0..=60).map(|i| i * SECOND / 60).collect();
        let last = *q.back().unwrap();
        assert!((rate(&q, last).unwrap() - 60.0).abs() < 0.01);
        assert_eq!(rate(&q, last + 3 * SECOND), None);
        assert_eq!(rate(&VecDeque::from([5]), 5), None);
        assert_eq!(rate(&VecDeque::new(), 5), None);
    }
}

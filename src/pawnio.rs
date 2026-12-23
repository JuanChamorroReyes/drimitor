//! Temperatura de CPU Intel y RAM DDR5 a través del driver firmado PawnIO.
//!
//! La temperatura vive en registros MSR que solo se pueden leer desde el kernel.
//! Aquí únicamente se LEEN registros; nunca se escribe ninguno.

use crate::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::Threading::*;

static MSR_MODULE: &[u8] = include_bytes!("../assets/IntelMSR.bin");
static SMBUS_MODULE: &[u8] = include_bytes!("../assets/SmbusI801.bin");

const DEVICE_TYPE: u32 = 41394 << 16;
const IOCTL_LOAD: u32 = DEVICE_TYPE | (0x821 << 2);
const IOCTL_EXEC: u32 = DEVICE_TYPE | (0x841 << 2);
const FN_NAME_LEN: usize = 32;

const IA32_THERM_STATUS: u64 = 0x19C;
const TEMPERATURE_TARGET: u64 = 0x1A2;
const PACKAGE_THERM_STATUS: u64 = 0x1B1;

#[derive(Clone, PartialEq, Debug, Default)]
pub enum Status {
    #[default]
    NotInstalled,
    NeedsAdmin,
    Error(u32),
    Ok,
}

/// Módulo firmado cargado en el driver.
struct Module(HANDLE);

impl Module {
    fn load(blob: &[u8]) -> Result<Self, Status> {
        unsafe {
            let handle = CreateFileW(
                wide(r"\\?\GLOBALROOT\Device\PawnIO").as_ptr(),
                GENERIC_READ | GENERIC_WRITE,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                null(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            );
            if handle == INVALID_HANDLE_VALUE {
                return Err(match GetLastError() {
                    ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => Status::NotInstalled,
                    ERROR_ACCESS_DENIED => Status::NeedsAdmin,
                    e => Status::Error(e),
                });
            }
            let module = Module(handle);
            let (ptr, len, mut ret) = (blob.as_ptr().cast(), blob.len() as u32, 0);
            if DeviceIoControl(handle, IOCTL_LOAD, ptr, len, null_mut(), 0, &mut ret, null_mut()) == 0 {
                return Err(Status::Error(GetLastError()));
            }
            Ok(module)
        }
    }

    /// Ejecuta una función del módulo y devuelve la primera palabra de su salida.
    fn call<const OUT: usize>(&self, name: &str, args: &[u64]) -> Result<u64, u32> {
        let mut input = vec![0u8; FN_NAME_LEN];
        input[..name.len()].copy_from_slice(name.as_bytes());
        input.extend(args.iter().flat_map(|a| a.to_le_bytes()));
        let mut out = [0u64; OUT];
        let mut ret = 0u32;
        let ok = unsafe {
            DeviceIoControl(
                self.0,
                IOCTL_EXEC,
                input.as_ptr().cast(),
                input.len() as u32,
                out.as_mut_ptr().cast(),
                size_of_val(&out) as u32,
                &mut ret,
                null_mut(),
            )
        };
        match ok {
            0 => Err(unsafe { GetLastError() }),
            _ if ret < 8 => Err(ERROR_INVALID_DATA),
            _ => Ok(out[0]),
        }
    }
}

impl Drop for Module {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

pub struct IntelMsr {
    module: Module,
    tj_max: f64,
}

#[derive(Default)]
pub struct CpuTemps {
    pub package: Option<f64>,
    pub cores: Vec<Option<f64>>,
    pub throttling: bool,
}

impl IntelMsr {
    pub fn open() -> Result<Self, Status> {
        let mut msr = IntelMsr { module: Module::load(MSR_MODULE)?, tj_max: 0.0 };
        let target = msr.read(TEMPERATURE_TARGET).map_err(Status::Error)?;
        msr.tj_max = ((target >> 16) & 0xFF) as f64;
        Ok(msr)
    }

    fn read(&self, reg: u64) -> Result<u64, u32> {
        self.module.call::<1>("ioctl_read_msr", &[reg])
    }

    pub fn temps(&self, logical_cpus: usize) -> CpuTemps {
        // Los bits 22:16 indican cuántos grados faltan para llegar a TjMax.
        let below_tj = |v: u64| self.tj_max - ((v >> 16) & 0x7F) as f64;
        let mut t = CpuTemps::default();
        if let Ok(v) = self.read(PACKAGE_THERM_STATUS) {
            t.package = Some(below_tj(v));
            t.throttling = v & 1 != 0;
        }
        // El MSR por núcleo se lee en el núcleo donde corre el hilo.
        for cpu in 0..logical_cpus.min(64) {
            let old = unsafe { SetThreadAffinityMask(GetCurrentThread(), 1usize << cpu) };
            if old == 0 {
                t.cores.push(None);
                continue;
            }
            // Bit 31: lectura válida.
            let v = self.read(IA32_THERM_STATUS).ok().filter(|v| v >> 31 & 1 == 1);
            t.cores.push(v.map(below_tj));
            unsafe { SetThreadAffinityMask(GetCurrentThread(), old) };
        }
        t
    }
}

/// Sensores de temperatura de los módulos DDR5 (hub SPD5118), por el SMBus del chipset.
pub struct RamTemps {
    module: Module,
    mutex: HANDLE,
    addrs: Vec<u64>,
}

impl RamTemps {
    pub fn open() -> Option<Self> {
        let module = Module::load(SMBUS_MODULE).ok()?;
        // Nombre acordado entre programas de monitorización para no pisarse en el bus.
        let mutex =
            unsafe { CreateMutexW(null(), 0, wide(r"Global\Access_SMBUS.HTP.Method").as_ptr()) };
        if mutex.is_null() {
            return None;
        }
        let mut s = RamTemps { module, mutex, addrs: vec![] };
        // MR0 y MR1 identifican el chip: 0x51, 0x18.
        s.addrs = s.locked(|s| (0x50..=0x57).filter(|&a| s.read_word(a, 0) == Some(0x1851)).collect())?;
        (!s.addrs.is_empty()).then_some(s)
    }

    fn locked<T>(&self, f: impl FnOnce(&Self) -> T) -> Option<T> {
        unsafe {
            let w = WaitForSingleObject(self.mutex, 200);
            if w != WAIT_OBJECT_0 && w != WAIT_ABANDONED {
                return None;
            }
            let r = f(self);
            ReleaseMutex(self.mutex);
            Some(r)
        }
    }

    /// Lectura SMBus de 16 bits. Es la única operación que se hace en el bus.
    fn read_word(&self, addr: u64, reg: u64) -> Option<u16> {
        const READ: u64 = 1;
        const WORD_DATA: u64 = 3;
        let args = [addr, READ, reg, WORD_DATA, 0, 0, 0, 0, 0];
        self.module.call::<5>("ioctl_smbus_xfer", &args).ok().map(|v| v as u16)
    }

    pub fn read(&self) -> Vec<f64> {
        self.locked(|s| s.addrs.iter().filter_map(|&a| s.read_word(a, 0x31)).map(spd5118_celsius).collect())
            .unwrap_or_default()
    }
}

impl Drop for RamTemps {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.mutex) };
    }
}

/// Bits 12:2, complemento a dos, 0,25 °C por unidad.
fn spd5118_celsius(raw: u16) -> f64 {
    (((raw << 3) as i16) >> 5) as f64 * 0.25
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spd5118_conversion() {
        assert_eq!(spd5118_celsius(0x0190), 25.0);
        assert_eq!(spd5118_celsius(0x02A4), 42.25);
        assert_eq!(spd5118_celsius(0x1FF0), -1.0);
    }
}

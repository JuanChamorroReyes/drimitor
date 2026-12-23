//! Cliente HTTPS mínimo sobre WinHTTP: usa los certificados y el proxy de Windows.

use crate::wide;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::GetLastError;
use windows_sys::Win32::Networking::WinHttp::*;

pub enum Error {
    Status(u32),
    /// Sin conexión, tiempo de espera, certificado inválido…
    Network(u32),
    Aborted,
}

struct Handle(*mut c_void);

impl Handle {
    fn new(h: *mut c_void) -> Result<Self, Error> {
        if h.is_null() { Err(last()) } else { Ok(Self(h)) }
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { WinHttpCloseHandle(self.0) };
    }
}

fn last() -> Error {
    Error::Network(unsafe { GetLastError() })
}

fn check(ok: i32) -> Result<(), Error> {
    if ok == 0 { Err(last()) } else { Ok(()) }
}

/// (seguro, host, puerto, ruta)
fn split_url(url: &str) -> Option<(bool, &str, u16, String)> {
    let (secure, rest) = match url.split_once("://")? {
        ("https", r) => (true, r),
        // Sin cifrar, solo contra el servidor local de pruebas.
        ("http", r) if r.starts_with("localhost") => (false, r),
        _ => return None,
    };
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, port) = match host.split_once(':') {
        Some((h, p)) => (h, p.parse().ok()?),
        None => (host, if secure { 443 } else { 80 }),
    };
    (!host.is_empty()).then(|| (secure, host, port, format!("/{path}")))
}

/// Descarga `url` entregando los datos a `sink`, que devuelve false para cancelar.
pub fn get(url: &str, mut sink: impl FnMut(&[u8]) -> bool) -> Result<(), Error> {
    let (secure, host, port, path) = split_url(url).ok_or(Error::Aborted)?;
    let agent = wide(concat!("Drimitor/", env!("CARGO_PKG_VERSION")));
    unsafe {
        let session = Handle::new(WinHttpOpen(
            agent.as_ptr(),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            null(),
            null(),
            0,
        ))?;
        WinHttpSetTimeouts(session.0, 10_000, 10_000, 20_000, 30_000);
        let conn = Handle::new(WinHttpConnect(session.0, wide(host).as_ptr(), port, 0))?;
        let flags = if secure { WINHTTP_FLAG_SECURE } else { 0 };
        let req = Handle::new(WinHttpOpenRequest(
            conn.0,
            wide("GET").as_ptr(),
            wide(&path).as_ptr(),
            null(),
            null(),
            null(),
            flags,
        ))?;
        check(WinHttpSendRequest(req.0, null(), 0, null(), 0, 0, 0))?;
        check(WinHttpReceiveResponse(req.0, null_mut()))?;
        let (mut status, mut len) = (0u32, 4u32);
        check(WinHttpQueryHeaders(
            req.0,
            WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER,
            null(),
            (&raw mut status).cast(),
            &mut len,
            null_mut(),
        ))?;
        if status != 200 {
            return Err(Error::Status(status));
        }
        let mut buf = vec![0u8; 64 * 1024];
        loop {
            let mut n = 0;
            check(WinHttpReadData(req.0, buf.as_mut_ptr().cast(), buf.len() as u32, &mut n))?;
            if n == 0 {
                return Ok(());
            }
            if !sink(&buf[..n as usize]) {
                return Err(Error::Aborted);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::split_url;

    #[test]
    fn urls() {
        assert_eq!(split_url("https://a.b/c/d?e"), Some((true, "a.b", 443, "/c/d?e".into())));
        assert_eq!(split_url("http://localhost:81/x"), Some((false, "localhost", 81, "/x".into())));
        assert_eq!(split_url("http://github.com/x"), None);
        assert_eq!(split_url("ftp://a"), None);
        assert_eq!(split_url("https:///x"), None);
    }
}

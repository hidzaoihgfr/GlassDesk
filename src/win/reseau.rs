//! Lit une adresse sur internet, pour les mises à jour. Rien n'est envoyé : ni nom, ni réglage.
use super::wide;
use anyhow::{bail, Context, Result};
use windows::core::{w, PCWSTR};
use windows::Win32::Networking::WinHttp::*;

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe {
            let _ = WinHttpCloseHandle(self.0);
        }
    }
}
fn open(h: *mut core::ffi::c_void) -> Result<Handle> {
    if h.is_null() {
        return Err(windows::core::Error::from_thread()).context("internet est injoignable");
    }
    Ok(Handle(h))
}

/// Lit une adresse en « https », jusqu'à cette taille.
pub fn get(url: &str, most: usize) -> Result<Vec<u8>> {
    let (host, path) = url.strip_prefix("https://").and_then(|u| u.split_once('/')).context("adresse inattendue")?;
    let (host, path) = (wide(host), wide(&format!("/{path}")));
    unsafe {
        let s = open(WinHttpOpen(w!("GlassDesk"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        WinHttpSetTimeouts(s.0, 10_000, 10_000, 15_000, 30_000)?;
        let c = open(WinHttpConnect(s.0, PCWSTR(host.as_ptr()), 443, 0))?;
        let r = open(WinHttpOpenRequest(c.0, w!("GET"), PCWSTR(path.as_ptr()), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut())?;
        let (mut code, mut n) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut code as *mut _ as *mut _), &mut n, std::ptr::null_mut())?;
        if code != 200 {
            bail!("réponse {code}");
        }
        let mut out = vec![];
        let mut b = vec![0u8; 64 * 1024];
        loop {
            let mut got = 0u32;
            WinHttpReadData(r.0, b.as_mut_ptr() as *mut _, b.len() as u32, &mut got)?;
            if got == 0 {
                return Ok(out);
            }
            out.extend_from_slice(&b[..got as usize]);
            if out.len() > most {
                bail!("fichier trop gros");
            }
        }
    }
}

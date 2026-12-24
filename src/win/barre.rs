//! La barre des tâches, vue de GlassDesk : charge `barre.dll` dans l'explorateur, puis lui envoie les réglages.
use super::wide;
use anyhow::{bail, Context, Result};
use std::path::Path;
use windows::core::{s, w, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Les mêmes que dans `barre/src/lib.rs`.
const ID: GUID = GUID::from_u128(0x6d3f1a52_9c0e_4b7e_a1d4_5b0c7e2f8a31);
const CLASS: PCWSTR = w!("GlassDeskBarre1");
const SET: u32 = WM_APP + 1;

/// Les fenêtres par lesquelles la barre reçoit ses réglages. Vide : la bibliothèque n'est pas encore chargée.
fn doors() -> Vec<HWND> {
    let (mut v, mut last) = (vec![], None);
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, CLASS, None) } {
        if h.is_invalid() || v.contains(&h) {
            break;
        }
        v.push(h);
        last = Some(h);
    }
    v
}
pub fn is_loaded() -> bool {
    !doors().is_empty()
}

/// Le programme qui dessine la barre des tâches. `None` : il est en train de démarrer.
pub fn explorer() -> Option<u32> {
    unsafe {
        let h = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

/// Envoie un réglage : `look` 0 normale, 1 transparente, 2 verre ; `veil` : voile noir. `false` : pas encore chargée.
pub fn set(look: u8, veil: u8) -> bool {
    let doors = doors();
    let pid = std::process::id() as isize;
    for h in &doors {
        unsafe {
            let _ = SendMessageTimeoutW(*h, SET, WPARAM(look as usize | (veil as usize) << 8), LPARAM(pid), SMTO_ABORTIFHUNG, 2000, None);
        }
    }
    !doors.is_empty()
}

type Attach = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> HRESULT;

/// Demande à Windows de charger la bibliothèque dans l'explorateur, avec son premier réglage.
pub fn load(library: &Path, look: u8, veil: u8) -> Result<()> {
    let pid = explorer().context("la barre des tâches n'est pas encore là")?;
    let path = wide(&library.to_string_lossy());
    let first = wide(&format!("{look},{veil},{}", std::process::id()));
    unsafe {
        let m = LoadLibraryExW(w!("Windows.UI.Xaml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let f: Attach = std::mem::transmute(GetProcAddress(m, s!("InitializeXamlDiagnosticsEx")).context("ce Windows ne propose pas cette fonction")?);
        let mut last = HRESULT(0);
        // Chaque outil branché sur l'explorateur prend un numéro : on cherche le premier libre.
        for i in 1..=60 {
            let name = wide(&format!("VisualDiagConnection{i}"));
            last = f(PCWSTR(name.as_ptr()), pid, PCWSTR::null(), PCWSTR(path.as_ptr()), ID, PCWSTR(first.as_ptr()));
            if last != HRESULT::from_win32(ERROR_NOT_FOUND.0) {
                break;
            }
        }
        if last.is_err() {
            bail!("l'explorateur a refusé : {:#010x} {}", last.0, last.message());
        }
    }
    Ok(())
}

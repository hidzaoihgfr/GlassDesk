//! Pose sur le bouton Démarrer ce qui le détourne : la bibliothèque de la barre, chargée dans l'explorateur.
use crate::outils::*;
use windows::core::{s, w, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::ERROR_NOT_FOUND;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const ID: GUID = GUID::from_u128(0x6d3f1a52_9c0e_4b7e_a1d4_5b0c7e2f8a31);
type Attach = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> HRESULT;

pub fn load(library: &str) -> anyhow::Result<()> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(FindWindowW(w!("Shell_TrayWnd"), None)?, Some(&mut pid));
        let (path, first) = (wide(library), wide(&format!("3,0,{},3", std::process::id())));
        let m = LoadLibraryExW(w!("Windows.UI.Xaml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let f: Attach = std::mem::transmute(GetProcAddress(m, s!("InitializeXamlDiagnosticsEx")));
        for i in 1..=60 {
            let name = wide(&format!("VisualDiagConnection{i}"));
            let r = f(PCWSTR(name.as_ptr()), pid, PCWSTR::null(), PCWSTR(path.as_ptr()), ID, PCWSTR(first.as_ptr()));
            if r != HRESULT::from_win32(ERROR_NOT_FOUND.0) {
                r.ok()?;
                return Ok(());
            }
        }
    }
    anyhow::bail!("aucune connexion")
}

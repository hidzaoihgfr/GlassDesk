//! Le bureau de Windows : où poser un fond d'écran pour qu'il soit derrière les icônes.
use anyhow::{Context, Result};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Demande à l'explorateur de séparer le fond d'écran des icônes. Message connu, mais sans nom officiel.
const SPLIT: u32 = 0x052C;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    /// Fenêtre qui accueille le fond.
    pub host: HWND,
    /// Les icônes, quand elles sont dans la même fenêtre : le fond se glisse juste dessous.
    pub icons: Option<HWND>,
}

fn child(of: HWND, class: PCWSTR) -> Option<HWND> {
    unsafe { FindWindowExW(Some(of), None, class, None) }.ok().filter(|h| !h.is_invalid())
}

/// Trouve la place, en la demandant à l'explorateur s'il le faut.
pub fn place() -> Result<Place> {
    unsafe {
        let desk = FindWindowW(w!("Progman"), None).context("le bureau n'est pas encore là")?;
        SendMessageTimeoutW(desk, SPLIT, WPARAM(0xD), LPARAM(1), SMTO_NORMAL, 1000, None);
        // Depuis Windows 11 24H2, icônes et fond partagent la même fenêtre, dessinée directement par la carte graphique.
        let direct = GetWindowLongPtrW(desk, GWL_EXSTYLE) as u32 & WS_EX_NOREDIRECTIONBITMAP.0 != 0;
        if let Some(icons) = child(desk, w!("SHELLDLL_DefView")).filter(|_| direct) {
            return Ok(Place { host: desk, icons: Some(icons) });
        }
        // Avant : l'explorateur crée une fenêtre à part, juste derrière celle des icônes.
        unsafe extern "system" fn look(h: HWND, at: LPARAM) -> BOOL {
            if child(h, w!("SHELLDLL_DefView")).is_some() {
                if let Ok(back) = FindWindowExW(None, Some(h), w!("WorkerW"), None) {
                    if !back.is_invalid() {
                        *(at.0 as *mut Option<HWND>) = Some(back);
                    }
                }
            }
            true.into()
        }
        let mut found: Option<HWND> = None;
        let _ = EnumWindows(Some(look), LPARAM(&mut found as *mut _ as isize));
        if let Some(host) = found {
            return Ok(Place { host, icons: None });
        }
        Ok(Place { host: desk, icons: child(desk, w!("SHELLDLL_DefView")) })
    }
}

/// Rend une fenêtre du bureau plus ou moins visible, de 0 à 1.
pub fn reveal(window: HWND, how: f32) {
    unsafe {
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), (how.clamp(0.0, 1.0) * 255.0) as u8, LWA_ALPHA);
    }
}

/// Pose une fenêtre à sa place, sur ce rectangle du bureau. Elle est d'abord invisible.
pub fn settle(window: HWND, at: Place, r: RECT) -> Result<()> {
    unsafe {
        SetWindowLongPtrW(window, GWL_STYLE, (WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | WS_CLIPCHILDREN).0 as isize);
        // Sans cette couche, le bureau de Windows 11 récent ne montrerait pas la fenêtre.
        SetWindowLongPtrW(window, GWL_EXSTYLE, (WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 as isize);
        SetLayeredWindowAttributes(window, COLORREF(0), 0, LWA_ALPHA)?;
        SetParent(window, Some(at.host))?;
        let mut o = [POINT { x: r.left, y: r.top }];
        windows::Win32::Graphics::Gdi::MapWindowPoints(None, Some(at.host), &mut o);
        SetWindowPos(window, Some(at.icons.unwrap_or(HWND_TOP)), o[0].x, o[0].y, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_FRAMECHANGED | SWP_SHOWWINDOW)?;
        // Le fond d'écran de Windows doit rester dessous.
        if at.icons.is_some() {
            if let Some(back) = child(at.host, w!("WorkerW")) {
                let _ = SetWindowPos(back, Some(HWND_BOTTOM), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            }
        }
    }
    Ok(())
}

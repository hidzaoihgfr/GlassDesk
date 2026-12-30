//! Quand le fond d'écran ne se voit pas, il s'arrête : jeu, fenêtre agrandie, écran éteint, session verrouillée.
use std::sync::atomic::{AtomicBool, Ordering};
use windows::core::BOOL;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::StationsAndDesktops::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// L'écran est-il allumé ? Windows prévient la fenêtre de l'icône.
pub static SCREEN_ON: AtomicBool = AtomicBool::new(true);

#[derive(Clone, Debug, Default, PartialEq)]
pub struct View {
    /// Un jeu, ou autre chose en plein écran, est au premier plan.
    pub full: bool,
    /// Pour chaque écran : une fenêtre le couvre-t-elle ?
    pub hidden: Vec<bool>,
    /// Écran éteint, session verrouillée, écran de veille ou économie de batterie.
    pub away: bool,
    pub battery: bool,
}

fn inside(a: &RECT, b: &RECT) -> bool {
    b.left <= a.left && b.top <= a.top && b.right >= a.right && b.bottom >= a.bottom
}

fn class(h: HWND) -> String {
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut b) } as usize;
    String::from_utf16_lossy(&b[..n])
}
fn is_shell(h: HWND) -> bool {
    matches!(class(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "XamlExplorerHostIslandWindow" | "ForegroundStaging")
}

/// Place d'une fenêtre qui cache vraiment ce qu'il y a derrière elle.
unsafe fn solid(h: HWND) -> Option<RECT> {
    if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
        return None;
    }
    // Les surcouches des cartes graphiques et des enregistreurs couvrent l'écran, mais sont transparentes.
    let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(h, GWL_EXSTYLE) as u32);
    if ex.contains(WS_EX_TRANSPARENT) || ex.contains(WS_EX_NOACTIVATE) || (ex.contains(WS_EX_LAYERED) && ex.contains(WS_EX_TOPMOST)) || ex.contains(WS_EX_NOREDIRECTIONBITMAP) && ex.contains(WS_EX_TOOLWINDOW) {
        return None;
    }
    let mut cloaked = 0u32;
    let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as *mut _, 4);
    if cloaked != 0 || is_shell(h) {
        return None;
    }
    let mut r = RECT::default();
    DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, 16).or_else(|_| GetWindowRect(h, &mut r)).ok()?;
    Some(r)
}

/// Un jeu, ou autre chose en plein écran, est-il devant ? Répond tout de suite.
pub fn is_full() -> bool {
    use windows::Win32::Graphics::Gdi::*;
    unsafe {
        let front = GetForegroundWindow();
        let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        !front.is_invalid() && !IsZoomed(front).as_bool() && GetMonitorInfoW(MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() && solid(front).is_some_and(|r| inside(&m.rcMonitor, &r))
    }
}

/// Un jeu ou un film couvre-t-il un écran, même derrière une autre fenêtre ? Regarde toutes les fenêtres : à ne pas demander trop souvent.
pub fn is_full_somewhere() -> bool {
    use windows::Win32::Graphics::Gdi::*;
    unsafe extern "system" fn each(h: HWND, at: LPARAM) -> BOOL {
        let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let full = !IsZoomed(h).as_bool() && solid(h).is_some_and(|r| GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m).as_bool() && inside(&m.rcMonitor, &r));
        *(at.0 as *mut bool) |= full;
        (!full).into()
    }
    let mut found = false;
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut found as *mut _ as isize));
    }
    found
}

/// Session verrouillée : le bureau affiché n'est plus le nôtre.
pub fn is_locked() -> bool {
    unsafe {
        match OpenInputDesktop(DESKTOP_CONTROL_FLAGS(0), false, DESKTOP_SWITCHDESKTOP) {
            Ok(d) => {
                let _ = CloseDesktop(d);
                false
            }
            Err(_) => true,
        }
    }
}

/// `screens` : pour chaque écran, sa place entière et sa place sans la barre des tâches.
pub fn look(screens: &[(RECT, RECT)]) -> View {
    struct Seek<'a>(&'a [(RECT, RECT)], Vec<bool>);
    unsafe extern "system" fn each(h: HWND, at: LPARAM) -> BOOL {
        let s = &mut *(at.0 as *mut Seek);
        if let Some(r) = solid(h) {
            for (i, (_, work)) in s.0.iter().enumerate() {
                // La barre des tâches transparente laisse voir une bande du fond : trop peu pour le faire tourner.
                s.1[i] |= inside(work, &r);
            }
        }
        true.into()
    }
    unsafe {
        let mut s = Seek(screens, vec![false; screens.len()]);
        let _ = EnumWindows(Some(each), LPARAM(&mut s as *mut _ as isize));
        let front = GetForegroundWindow();
        let full = !front.is_invalid() && solid(front).is_some_and(|r| screens.iter().any(|(all, _)| inside(all, &r))) && !IsZoomed(front).as_bool();
        let mut p = SYSTEM_POWER_STATUS::default();
        let _ = GetSystemPowerStatus(&mut p);
        View { full, hidden: s.1, away: is_locked() || super::economiseur::is_on() || !SCREEN_ON.load(Ordering::Relaxed) || p.SystemStatusFlag == 1, battery: p.ACLineStatus == 0 }
    }
}

/// TranslucentTB est-il ouvert ? Les deux se disputeraient la barre.
pub fn rival() -> bool {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return false };
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = false;
        let mut more = Process32FirstW(s, &mut e).is_ok();
        while more && !found {
            found = super::text(&e.szExeFile).eq_ignore_ascii_case("TranslucentTB.exe");
            more = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
        found
    }
}

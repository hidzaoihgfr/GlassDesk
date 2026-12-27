//! L'icône près de l'horloge, et la fenêtre invisible qui la porte.
//! Cette fenêtre reçoit aussi les nouvelles de Windows : explorateur relancé, écrans changés ou éteints, et les demandes
//! d'un autre GlassDesk lancé en double.
use super::{fond, veille, wide};
use crate::app::{Bar, Status};
use crate::config::Look;
use crate::systeme::Desk;
use crate::{ordres, Order};
use anyhow::Result;
use std::sync::atomic::Ordering;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{RegisterPowerSettingNotification, POWERBROADCAST_SETTING};
use windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE;
use windows::Win32::System::Threading::{CreateMutexW, ReleaseMutex};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("GlassDeskZone");
/// L'icône a été touchée.
const ICON: u32 = WM_APP + 1;
/// Un autre GlassDesk demande : montrer la fenêtre, ou laisser la place.
const SHOW: u32 = WM_APP + 2;
const LEAVE: u32 = WM_APP + 3;
/// La fenêtre vient d'être fermée : dire une fois que GlassDesk reste là.
const TELL: u32 = WM_APP + 4;

struct Ctx {
    desk: Arc<Desk>,
    tell: Sender<Order>,
    /// L'explorateur a redémarré : icône, fond et barre sont à remettre.
    again: u32,
}
static CTX: OnceLock<Ctx> = OnceLock::new();

fn status(d: &Desk) -> &'static str {
    match (d.overall(), &*d.shared.bar.lock()) {
        (Status::Failed(_), _) | (_, Bar::Failed(_)) => "GlassDesk : un souci, ouvrez-le",
        (Status::Paused(_), _) => "GlassDesk : fond en pause",
        _ => "GlassDesk",
    }
}

fn copy(to: &mut [u16], s: &str) {
    let v: Vec<u16> = s.encode_utf16().take(to.len() - 1).collect();
    to[..v.len()].copy_from_slice(&v);
    to[v.len()] = 0;
}

/// `false` : la barre des tâches n'en veut pas pour l'instant.
unsafe fn icon(hwnd: HWND, what: NOTIFY_ICON_MESSAGE, tip: &str, balloon: Option<&str>) -> bool {
    let mut d = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uCallbackMessage: ICON, ..Default::default() };
    if what != NIM_DELETE {
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        // L'icône du programme, posée par la compilation sous le numéro 1.
        d.hIcon = GetModuleHandleW(None).ok().and_then(|m| LoadIconW(Some(m.into()), PCWSTR(1 as *const u16)).ok()).or_else(|| LoadIconW(None, IDI_APPLICATION).ok()).unwrap_or_default();
        copy(&mut d.szTip, tip);
        if let Some(b) = balloon {
            d.uFlags |= NIF_INFO;
            copy(&mut d.szInfoTitle, "GlassDesk");
            copy(&mut d.szInfo, b);
        }
    }
    Shell_NotifyIconW(what, &d).as_bool()
}

unsafe fn menu(hwnd: HWND, c: &Ctx) {
    let Ok(m) = CreatePopupMenu() else { return };
    let d = &c.desk;
    let (clear, start) = {
        let c = d.shared.config.lock();
        (c.look != Look::Plain, c.menu)
    };
    let add = |id: usize, t: &str, on: bool| {
        let t = wide(t);
        let _ = AppendMenuW(m, if on { MF_STRING | MF_CHECKED } else { MF_STRING }, id, PCWSTR(t.as_ptr()));
    };
    add(1, "Ouvrir GlassDesk", false);
    let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
    add(2, "Barre des tâches transparente", clear);
    add(4, "Menu Démarrer en verre", start);
    if d.overall() != Status::Off {
        add(3, "Fond d'écran en pause", d.held());
    }
    let _ = AppendMenuW(m, MF_SEPARATOR, 0, PCWSTR::null());
    add(9, "Quitter", false);
    let _ = SetMenuDefaultItem(m, 1, 0);
    let mut at = POINT::default();
    let _ = GetCursorPos(&mut at);
    // Sans ça, le menu resterait ouvert quand on clique ailleurs.
    let _ = SetForegroundWindow(hwnd);
    let picked = TrackPopupMenu(m, TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON, at.x, at.y, None, hwnd, None).0;
    let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(m);
    match picked {
        1 => drop(c.tell.send(Order::Open)),
        2 => {
            let mut s = d.shared.config.lock();
            s.look = if clear { Look::Plain } else { Look::Clear };
            s.save();
            drop(s);
            d.dress();
        }
        3 => d.hold(!d.held()),
        4 => {
            let mut s = d.shared.config.lock();
            s.menu = !start;
            s.save();
            drop(s);
            d.dress();
        }
        9 => drop(c.tell.send(Order::Quit)),
        _ => {}
    }
    crate::ui::wake();
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let Some(c) = CTX.get() else { return DefWindowProcW(hwnd, msg, wp, lp) };
    let order = |o: Order| {
        let _ = c.tell.send(o);
        crate::ui::wake();
        LRESULT(0)
    };
    match msg {
        ICON if matches!(lp.0 as u32, WM_LBUTTONUP | NIN_BALLOONUSERCLICK) => order(Order::Open),
        ICON if lp.0 as u32 == WM_RBUTTONUP => {
            menu(hwnd, c);
            LRESULT(0)
        }
        // Pulse demande quelque chose, à la voix de quelqu'un.
        WM_COPYDATA if lp.0 != 0 => {
            let d = &*(lp.0 as *const COPYDATASTRUCT);
            if d.dwData != ordres::MARK || d.lpData.is_null() || d.cbData > 1024 {
                return LRESULT(0);
            }
            let text = String::from_utf8_lossy(std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize)).into_owned();
            let r = ordres::obey(&c.desk, &text);
            crate::ui::wake();
            LRESULT(r as isize)
        }
        SHOW => order(Order::Open),
        LEAVE => order(Order::Quit),
        TELL => {
            icon(hwnd, NIM_MODIFY, status(&c.desk), Some("GlassDesk reste ici, près de l'horloge."));
            LRESULT(0)
        }
        WM_TIMER => {
            thread_local!(static LAST: std::cell::Cell<&'static str> = const { std::cell::Cell::new("") });
            let tip = status(&c.desk);
            // Au démarrage de Windows, la barre des tâches n'est pas toujours prête : on recommence jusqu'à ce que l'icône y soit.
            if LAST.get() != tip && (icon(hwnd, NIM_MODIFY, tip, None) || icon(hwnd, NIM_ADD, tip, None)) {
                LAST.set(tip);
            }
            LRESULT(0)
        }
        WM_POWERBROADCAST => {
            if wp.0 as u32 == PBT_POWERSETTINGCHANGE && lp.0 != 0 {
                let s = &*(lp.0 as *const POWERBROADCAST_SETTING);
                if s.PowerSetting == GUID_CONSOLE_DISPLAY_STATE {
                    veille::SCREEN_ON.store(s.Data[0] != 0, Ordering::Relaxed);
                }
            }
            LRESULT(1)
        }
        WM_DISPLAYCHANGE => {
            c.desk.fond.order(fond::Order::Desk);
            DefWindowProcW(hwnd, msg, wp, lp)
        }
        m if m == c.again => {
            icon(hwnd, NIM_ADD, status(&c.desk), None);
            c.desk.fond.order(fond::Order::Desk);
            c.desk.dress();
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// L'icône disparaît quand on le lâche.
pub struct Zone(isize);

impl Zone {
    pub fn start(desk: Arc<Desk>, tell: Sender<Order>) -> Result<Zone> {
        let (ok, made) = channel::<Result<isize>>();
        std::thread::spawn(move || unsafe {
            let open = || -> Result<HWND> {
                let again = RegisterWindowMessageW(w!("TaskbarCreated"));
                let _ = CTX.set(Ctx { desk: desk.clone(), tell, again });
                let me = GetModuleHandleW(None)?;
                let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.into(), lpszClassName: CLASS, ..Default::default() };
                RegisterClassW(&class);
                // Invisible, mais fenêtre ordinaire : Windows n'annonce ces nouvelles qu'à celles-là.
                let hwnd = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("GlassDesk"), WS_POPUP, 0, 0, 0, 0, None, None, Some(me.into()), None)?;
                icon(hwnd, NIM_ADD, status(&desk), None);
                SetTimer(Some(hwnd), 1, 1500, None);
                let _ = RegisterPowerSettingNotification(HANDLE(hwnd.0), &GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
                Ok(hwnd)
            };
            match open() {
                Ok(h) => drop(ok.send(Ok(h.0 as isize))),
                Err(e) => return drop(ok.send(Err(e))),
            }
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        });
        Ok(Zone(made.recv()??))
    }

    /// Prévient, une seule fois, que GlassDesk continue après la fermeture de sa fenêtre.
    pub fn tell(&self) {
        unsafe {
            let _ = PostMessageW(Some(HWND(self.0 as *mut _)), TELL, WPARAM(0), LPARAM(0));
        }
    }
}

impl Drop for Zone {
    fn drop(&mut self) {
        unsafe {
            icon(HWND(self.0 as *mut _), NIM_DELETE, "", None);
        }
    }
}

// ---------------- Un seul GlassDesk à la fois ----------------

fn other() -> Option<HWND> {
    unsafe { FindWindowW(CLASS, None) }.ok().filter(|h| !h.is_invalid())
}

fn ask(what: u32) {
    if let Some(h) = other() {
        unsafe {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            // L'autre GlassDesk pourra ainsi passer au premier plan.
            let _ = AllowSetForegroundWindow(pid);
            let _ = PostMessageW(Some(h), what, WPARAM(0), LPARAM(0));
        }
    }
}

/// Place tenue par ce GlassDesk, rendue quand on la lâche.
pub struct Only(HANDLE);
impl Drop for Only {
    fn drop(&mut self) {
        unsafe {
            let _ = ReleaseMutex(self.0);
            let _ = CloseHandle(self.0);
        }
    }
}

/// Prend la place, ou montre le GlassDesk déjà ouvert. `quiet` : au démarrage de Windows, on ne montre rien.
/// `wait` : l'ancien est en train de partir (mise à jour).
pub fn only(quiet: bool, wait: Duration) -> Option<Only> {
    let until = Instant::now() + wait;
    loop {
        unsafe {
            let h = CreateMutexW(None, true, w!("Local\\GlassDeskUnique")).ok()?;
            if GetLastError() != ERROR_ALREADY_EXISTS {
                return Some(Only(h));
            }
            let _ = CloseHandle(h);
        }
        if Instant::now() >= until {
            if !quiet {
                ask(SHOW);
            }
            return None;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Demande au GlassDesk ouvert de partir, et attend qu'il l'ait fait.
pub fn make_room() -> bool {
    let until = Instant::now() + Duration::from_secs(12);
    while other().is_some() {
        if Instant::now() > until {
            return false;
        }
        ask(LEAVE);
        std::thread::sleep(Duration::from_millis(300));
    }
    true
}

/// Petit message de Windows, pour ce qui se passe sans fenêtre.
pub fn say(t: &str) {
    let t = wide(t);
    unsafe {
        MessageBoxW(None, PCWSTR(t.as_ptr()), w!("GlassDesk"), MB_OK | MB_ICONINFORMATION);
    }
}

/// Essais : l'ordre d'un autre programme, comme Pulse l'envoie.
#[cfg(feature = "essai")]
pub fn send(order: &str) -> isize {
    let Some(h) = other() else { return -1 };
    let d = COPYDATASTRUCT { dwData: ordres::MARK, cbData: order.len() as u32, lpData: order.as_ptr() as *mut _ };
    unsafe { SendMessageW(h, WM_COPYDATA, Some(WPARAM(0)), Some(LPARAM(&d as *const _ as isize))) }.0
}

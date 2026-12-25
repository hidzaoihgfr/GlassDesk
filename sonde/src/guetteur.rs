//! Ce que ferait GlassDesk : guetter la touche Windows seule, et montrer son propre menu.
use crate::outils::*;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, Ordering::Relaxed};
use std::time::Instant;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Nos propres touches, pour les reconnaître au passage.
const MARK: usize = 0x474c4153;
const TOGGLE: u32 = WM_APP + 1;
const HOOK: u32 = WM_APP + 2;
const UNHOOK: u32 = WM_APP + 3;
/// Un clic sur le bouton Démarrer, rapporté par la barre des tâches.
const START: u32 = WM_APP + 9;

static HELD: AtomicBool = AtomicBool::new(false);
static ALONE: AtomicBool = AtomicBool::new(false);
static WINDOW: AtomicI64 = AtomicI64::new(0);
static SEEN: AtomicU32 = AtomicU32::new(0);
/// Dernier signe de vie de la fenêtre, et moment où la touche a été relâchée, en microsecondes.
static BEAT: AtomicI64 = AtomicI64::new(0);
static ASKED: AtomicI64 = AtomicI64::new(0);

fn clock() -> i64 {
    static T: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    T.get_or_init(Instant::now).elapsed().as_micros() as i64
}
fn say(s: &str) {
    use std::io::Write;
    println!("{s}");
    let _ = std::io::stdout().flush();
}

fn put(keys: &[(VIRTUAL_KEY, bool)]) {
    let v: Vec<INPUT> = keys
        .iter()
        .map(|(k, up)| {
            let mut f = if *up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
            if matches!(*k, VK_LWIN | VK_RWIN) {
                f |= KEYEVENTF_EXTENDEDKEY;
            }
            INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: *k, dwFlags: f, dwExtraInfo: MARK, ..Default::default() } } }
        })
        .collect();
    unsafe { SendInput(&v, std::mem::size_of::<INPUT>() as i32) };
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if k.dwExtraInfo != MARK {
            if matches!(k.vkCode, 0x5B | 0x5C) {
                SEEN.fetch_add(1, Relaxed);
                if down {
                    if !HELD.swap(true, Relaxed) {
                        ALONE.store(true, Relaxed);
                    }
                } else if HELD.swap(false, Relaxed) && ALONE.load(Relaxed) && clock() - BEAT.load(Relaxed) < 500_000 {
                    // Une touche qui n'existe pas s'intercale : Windows croit à un raccourci, et n'ouvre pas son menu.
                    ASKED.store(clock(), Relaxed);
                    let _ = PostMessageW(Some(HWND(WINDOW.load(Relaxed) as *mut _)), TOGGLE, WPARAM(0), LPARAM(0));
                    put(&[(VIRTUAL_KEY(0xE8), false), (VIRTUAL_KEY(0xE8), true), (VIRTUAL_KEY(k.vkCode as u16), true)]);
                    return LRESULT(1);
                }
            } else if down && HELD.load(Relaxed) {
                ALONE.store(false, Relaxed);
            }
        }
    }
    CallNextHookEx(None, code, w, l)
}

/// Le fil qui guette ne fait rien d'autre : il répond toujours tout de suite.
fn watch() -> u32 {
    let (ok, made) = std::sync::mpsc::channel();
    std::thread::spawn(move || unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        let mut h: Option<HHOOK> = None;
        let mut m = MSG::default();
        let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
        let _ = ok.send(GetCurrentThreadId());
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            match m.message {
                HOOK if h.is_none() => {
                    h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), GetModuleHandleW(None).ok().map(|m| m.into()), 0).ok();
                    say(&format!("GUETTE {}", h.is_some()));
                }
                UNHOOK => {
                    if let Some(h) = h.take() {
                        say(&format!("NE GUETTE PLUS {}", UnhookWindowsHookEx(h).is_ok()));
                    }
                }
                _ => {}
            }
        }
    });
    made.recv().unwrap_or_default()
}

unsafe fn show(h: HWND) {
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    let mut m = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
    let _ = GetMonitorInfoW(MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST), &mut m);
    let (r, w, hh) = (m.rcWork, 620, 560);
    let _ = SetWindowPos(h, Some(HWND_TOPMOST), (r.left + r.right - w) / 2, r.bottom - hh - 12, w, hh, SWP_SHOWWINDOW | SWP_NOACTIVATE);
    // Un mouvement de souris nul : Windows accepte alors que cette fenêtre passe devant.
    SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], std::mem::size_of::<INPUT>() as i32);
    let ok = SetForegroundWindow(h).as_bool();
    let _ = SetFocus(Some(h));
    let _ = UpdateWindow(h);
    let _ = DwmFlush();
    say(&format!("OUVERT en {:.1} ms, devant : {} ({ok})", (clock() - ASKED.load(Relaxed)) as f64 / 1000.0, GetForegroundWindow() == h));
}

unsafe extern "system" fn on_message(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        TOGGLE => {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_HIDE);
                say("FERMÉ par la touche");
            } else {
                show(h);
            }
            LRESULT(0)
        }
        START => {
            say(&format!("BOUTON {}", wp.0));
            ASKED.store(clock(), Relaxed);
            if wp.0 == 2 {
                // Le clic droit garde le menu de Windows, celui de Windows + X.
                put(&[(VK_LWIN, false), (VIRTUAL_KEY(b'X' as u16), false), (VIRTUAL_KEY(b'X' as u16), true), (VK_LWIN, true)]);
            } else {
                on_message(h, TOGGLE, WPARAM(0), LPARAM(0));
            }
            LRESULT(0)
        }
        WM_TIMER => {
            BEAT.store(clock(), Relaxed);
            static TOLD: AtomicU32 = AtomicU32::new(0);
            let n = SEEN.load(Relaxed);
            if TOLD.swap(n, Relaxed) != n {
                say(&format!("TOUCHES WINDOWS VUES {n}"));
            }
            LRESULT(0)
        }
        WM_CHAR if wp.0 >= 32 => {
            say(&format!("LETTRE {}", char::from_u32(wp.0 as u32).unwrap_or('?')));
            LRESULT(0)
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => {
            let _ = ShowWindow(h, SW_HIDE);
            say("FERMÉ par Échap");
            LRESULT(0)
        }
        WM_ACTIVATE if wp.0 as u32 & 0xffff == WA_INACTIVE => {
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_HIDE);
                say("FERMÉ à côté");
            }
            LRESULT(0)
        }
        WM_PAINT => {
            let mut p = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut p);
            FillRect(dc, &p.rcPaint, HBRUSH(GetStockObject(BLACK_BRUSH).0));
            SetTextColor(dc, COLORREF(0x00ffffff));
            SetBkMode(dc, TRANSPARENT);
            let mut r = RECT { left: 30, top: 30, right: 600, bottom: 80 };
            DrawTextW(dc, &mut wide("Notre menu, pour l'essai"), &mut r, DT_LEFT);
            let _ = EndPaint(h, &p);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, wp, lp),
    }
}

/// Un jeu couvre-t-il tout un écran ?
fn is_game() -> bool {
    unsafe {
        let h = GetForegroundWindow();
        let d = describe(h);
        if h.is_invalid() || d.starts_with("explorer.exe") || d.contains("StartMenuExperienceHost") || d.contains("SearchHost") || IsZoomed(h).as_bool() {
            return false;
        }
        let (mut r, mut m) = (RECT::default(), MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() });
        let _ = GetWindowRect(h, &mut r);
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
        let a = m.rcMonitor;
        r.left <= a.left && r.top <= a.top && r.right >= a.right && r.bottom >= a.bottom
    }
}

/// `library` : la partie qui se pose sur le bouton Démarrer. `stuck` : la fenêtre se fige, pour voir.
pub fn run(library: Option<&str>, stuck: bool) -> anyhow::Result<()> {
    unsafe {
        let me = GetModuleHandleW(None)?;
        let c = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.into(), lpszClassName: w!("SondeMenu"), hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&c);
        let h = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST, w!("SondeMenu"), w!("Menu"), WS_POPUP, 0, 0, 620, 560, None, None, Some(me.into()), None)?;
        // Le verre de Windows : flou, sombre, coins ronds.
        let set = |a: DWMWINDOWATTRIBUTE, v: i32| DwmSetWindowAttribute(h, a, &v as *const _ as *const _, 4).is_ok();
        let ok = [set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1), set(DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0), set(DWMWA_WINDOW_CORNER_PREFERENCE, 2)];
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 });
        say(&format!("VERRE sombre {}, flou {}, coins {}", ok[0], ok[1], ok[2]));
        WINDOW.store(h.0 as i64, Relaxed);
        clock();
        BEAT.store(clock(), Relaxed);
        SetTimer(Some(h), 1, 100, None);
        let id = watch();
        let _ = PostThreadMessageW(id, HOOK, WPARAM(0), LPARAM(0));
        std::thread::spawn(move || {
            let mut game = false;
            loop {
                pause(200);
                let now = is_game();
                if now != game {
                    game = now;
                    say(&format!("JEU {game}"));
                    let _ = PostThreadMessageW(id, if game { UNHOOK } else { HOOK }, WPARAM(0), LPARAM(0));
                }
            }
        });
        if let Some(l) = library {
            say(&format!("BARRE {:?}", crate::barre::load(l)));
        }
        pause(200);
        say("PRÊT");
        if stuck {
            std::thread::sleep(std::time::Duration::from_secs(3600));
        }
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
    Ok(())
}

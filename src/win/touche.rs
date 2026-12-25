//! La touche Windows, quand elle est pressée seule. Les autres touches ne servent qu'à savoir si elle fait partie d'un
//! raccourci : elles passent toutes, telles quelles, et rien n'est gardé.
use super::{menu, veille};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::channel;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Nos propres touches, pour les reconnaître au passage.
const MARK: usize = 0x474c4153;
/// Une touche qui n'existe sur aucun clavier.
const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// La fenêtre du menu.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// La touche est-elle enfoncée, depuis quand Windows la répète, et toujours seule ?
static HELD: AtomicBool = AtomicBool::new(false);
static LAST: AtomicU32 = AtomicU32::new(0);
static ALONE: AtomicBool = AtomicBool::new(false);
/// Essais : ce fil guette-t-il en ce moment ?
pub static WATCHING: AtomicBool = AtomicBool::new(false);

/// Presse et relâche des touches, à la place de la personne.
pub fn press(keys: &[(VIRTUAL_KEY, bool)]) {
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

/// Le menu est-il là pour répondre ? Figé ou parti, il laisse la touche à Windows.
fn is_answered() -> bool {
    let mut r = 0usize;
    unsafe { SendMessageTimeoutW(HWND(WINDOW.load(Relaxed) as *mut _), menu::ASK, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 90, Some(&mut r)) };
    r == 1
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if k.dwExtraInfo != MARK {
            if matches!(k.vkCode, 0x5B | 0x5C) {
                if down {
                    // Tenue, elle se répète sans arrêt. Après Windows + L, son relâchement n'est jamais vu : elle repart à neuf.
                    let again = k.time.wrapping_sub(LAST.swap(k.time, Relaxed)) < 1200;
                    if !(HELD.swap(true, Relaxed) && again) {
                        // Déjà avec Ctrl, Alt ou Maj : c'est un raccourci, Windows s'en occupe.
                        ALONE.store(![VK_CONTROL, VK_MENU, VK_SHIFT].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0), Relaxed);
                    }
                } else if HELD.swap(false, Relaxed) && ALONE.load(Relaxed) && is_answered() {
                    // Une touche qui n'existe pas s'intercale : Windows croit à un raccourci, et n'ouvre pas son menu.
                    press(&[(NOTHING, false), (NOTHING, true), (VIRTUAL_KEY(k.vkCode as u16), true)]);
                    return LRESULT(1);
                }
            } else if down && HELD.load(Relaxed) {
                ALONE.store(false, Relaxed);
            }
        }
    }
    CallNextHookEx(None, code, w, l)
}

/// Guette la touche, tant qu'on le garde. Rien n'est guetté pendant un jeu, ni rien d'autre en plein écran.
pub struct Guard {
    thread: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Guard {
    pub fn start(window: HWND) -> Guard {
        WINDOW.store(window.0 as isize, Relaxed);
        let (ok, made) = channel();
        let join = std::thread::spawn(move || unsafe {
            // Ce fil ne fait rien d'autre : il répond toujours tout de suite.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            let mut m = MSG::default();
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
            let _ = ok.send(GetCurrentThreadId());
            let me = GetModuleHandleW(None).ok().map(|m| m.into());
            let mut hook: Option<HHOOK> = None;
            let mut seen = GetTickCount();
            let mut look = |hook: &mut Option<HHOOK>| {
                let now = GetTickCount();
                // Au réveil du PC, Windows a pu oublier ce fil : on se représente.
                let slept = now.wrapping_sub(std::mem::replace(&mut seen, now)) > 5000;
                let full = veille::is_full();
                if full || slept {
                    if let Some(h) = hook.take() {
                        let _ = UnhookWindowsHookEx(h);
                        HELD.store(false, Relaxed);
                    }
                }
                if !full && hook.is_none() {
                    *hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), me, 0).ok();
                }
                WATCHING.store(hook.is_some(), Relaxed);
            };
            look(&mut hook);
            SetTimer(None, 0, 250, None);
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                if m.message == WM_TIMER {
                    look(&mut hook);
                }
            }
            if let Some(h) = hook {
                let _ = UnhookWindowsHookEx(h);
            }
            WATCHING.store(false, Relaxed);
        });
        Guard { thread: made.recv().unwrap_or_default(), join: Some(join) }
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

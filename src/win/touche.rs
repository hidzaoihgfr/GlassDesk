//! La touche Windows, quand elle est pressée seule. Les autres touches ne servent qu'à savoir si elle fait partie d'un
//! raccourci : elles passent toutes, telles quelles, et rien n'est gardé.
use super::{dessus, economiseur, menu, veille};
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicUsize, Ordering::Relaxed};
use std::sync::mpsc::channel;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Nos propres touches, pour les reconnaître au passage.
const MARK: usize = 0x474c4153;
/// Une touche qui n'existe sur aucun clavier. Avec la touche Windows, elle forme un raccourci réservé au menu : Windows laisse
/// toujours passer devant celui dont on vient de presser le raccourci.
const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);

/// Une fenêtre invisible, sur le même fil : la barre des tâches lui confie les clics du bouton Démarrer.
/// Son nom et ce message sont les mêmes que dans `barre/src/porte.rs`.
const CLASS: PCWSTR = w!("GlassDeskTouche");
const START: u32 = WM_APP + 9;
/// Les minuteries : regarder s'il y a un jeu, et vérifier que le menu a bien répondu.
const LOOK: usize = 1;
const CHECK: usize = 2;

/// La fenêtre du menu, et celle de ce fil.
static MENU: AtomicIsize = AtomicIsize::new(0);
static MINE: AtomicIsize = AtomicIsize::new(0);
/// Le menu est-il en état de s'ouvrir ?
pub static READY: AtomicBool = AtomicBool::new(false);
/// Depuis quand le fil du menu travaille, sans écouter. Zéro : il écoute.
pub static BUSY: AtomicU32 = AtomicU32::new(0);
/// Les demandes sont numérotées : la dernière faite, la dernière reçue par le menu, et la dernière abandonnée.
static ASKED: AtomicU32 = AtomicU32::new(0);
static TAKEN: AtomicU32 = AtomicU32::new(0);
static DROPPED: AtomicU32 = AtomicU32::new(0);
/// Ce qui était demandé : 0 pour la touche, 1 pour un clic gauche sur le bouton, 2 pour un clic droit.
static WHAT: AtomicUsize = AtomicUsize::new(0);
/// La touche est-elle enfoncée, depuis quand Windows la répète, et toujours seule ?
static HELD: AtomicBool = AtomicBool::new(false);
static LAST: AtomicU32 = AtomicU32::new(0);
static ALONE: AtomicBool = AtomicBool::new(false);
/// Pressée pendant l'écran de veille : elle le fait partir, et c'est tout.
static HUSH: AtomicBool = AtomicBool::new(false);
/// Guetter aussi pendant un jeu, ou autre chose en plein écran ? Sinon, plus rien n'est écouté tant qu'il est devant.
pub static OVER: AtomicBool = AtomicBool::new(true);
/// Essais : ce fil guette-t-il en ce moment ?
pub static WATCHING: AtomicBool = AtomicBool::new(false);

/// Réserve ce raccourci à la fenêtre du menu.
pub fn reserve(h: HWND) {
    if let Err(e) = unsafe { RegisterHotKey(Some(h), 1, MOD_WIN | MOD_NOREPEAT, NOTHING.0 as u32) } {
        crate::journal!("menu Démarrer, raccourci : {e}");
    }
}

/// Alt lève le verrou qui empêche une fenêtre de passer devant. Accompagnée, elle n'ouvre le menu d'aucune application.
pub fn unlock() {
    press(&[(VK_MENU, false), (NOTHING, false), (NOTHING, true), (VK_MENU, true)]);
}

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

/// Le fil du menu travaille depuis trop longtemps. Les deux heures viennent d'une horloge grossière : `since` peut même être
/// un peu plus tard que `now`.
fn is_stuck(since: u32, now: u32) -> bool {
    since != 0 && now.wrapping_sub(since) as i32 > 700
}

/// Confie une demande au menu. `false` : il ne peut pas répondre, elle reste à Windows.
fn ask(what: usize) -> bool {
    unsafe {
        if !READY.load(Relaxed) || is_stuck(BUSY.load(Relaxed), GetTickCount()) {
            return false;
        }
        let n = ASKED.fetch_add(1, Relaxed) + 1;
        WHAT.store(what, Relaxed);
        let sent = PostMessageW(Some(HWND(MENU.load(Relaxed) as *mut _)), menu::ASK, WPARAM(what), LPARAM(n as isize)).is_ok();
        if sent {
            SetTimer(Some(HWND(MINE.load(Relaxed) as *mut _)), CHECK, 400, None);
        } else {
            // Personne à qui parler : Windows s'en charge tout de suite, il n'y a rien à vérifier.
            TAKEN.store(n, Relaxed);
        }
        sent
    }
}
/// Le menu a reçu cette demande. `false` : trop tard, Windows s'en est chargé.
pub fn take(n: u32) -> bool {
    TAKEN.store(n, Relaxed);
    n > DROPPED.load(Relaxed)
}
/// Le menu est figé : Windows ouvre le sien à sa place.
fn give_up() {
    let n = ASKED.load(Relaxed);
    if TAKEN.load(Relaxed) < n && DROPPED.swap(n, Relaxed) < n {
        theirs(WHAT.load(Relaxed) == 2);
    }
}
/// Le menu de Windows est-il déjà ouvert ? La touche le referme alors, comme d'habitude.
fn is_theirs_open() -> bool {
    let belongs = |h: HWND, to: &[&str]| {
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        super::musique::file_of(pid).is_some_and(|f| to.iter().any(|n| f.ends_with(n)))
    };
    const START: &str = "StartMenuExperienceHost.exe";
    if !belongs(unsafe { GetForegroundWindow() }, &[START, "SearchHost.exe"]) {
        return false;
    }
    // Sa recherche s'ouvre aussi toute seule, avec Windows + S : c'est le menu lui-même qui compte.
    let mut last = None;
    for _ in 0..40 {
        let Some(h) = unsafe { FindWindowExW(None, last, w!("Windows.UI.Core.CoreWindow"), None) }.ok().filter(|h| !h.is_invalid()) else { break };
        let mut hidden = 0u32;
        let _ = unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as *mut _, 4) };
        if hidden == 0 && belongs(h, &[START]) {
            return true;
        }
        last = Some(h);
    }
    false
}
/// Le menu de Windows, ou celui du clic droit sur son bouton.
pub fn theirs(right: bool) {
    let x = VIRTUAL_KEY(b'X' as u16);
    if right {
        press(&[(VK_LWIN, false), (x, false), (x, true), (VK_LWIN, true)]);
    } else {
        press(&[(VK_LWIN, false), (VK_LWIN, true)]);
    }
}

unsafe extern "system" fn on_message(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        START => LRESULT(ask(wp.0) as isize),
        _ => DefWindowProcW(h, m, wp, lp),
    }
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
                        let alone = ![VK_CONTROL, VK_MENU, VK_SHIFT].iter().any(|k| GetAsyncKeyState(k.0 as i32) < 0);
                        ALONE.store(alone, Relaxed);
                        HUSH.store(alone && economiseur::is_on(), Relaxed);
                        if HUSH.load(Relaxed) {
                            economiseur::stop();
                        } else if alone && READY.load(Relaxed) {
                            // Le menu s'ouvrira peut-être dans un instant : qu'il se prépare.
                            let _ = PostMessageW(Some(HWND(MENU.load(Relaxed) as *mut _)), menu::SOON, WPARAM(0), LPARAM(0));
                        }
                    }
                } else if HELD.swap(false, Relaxed) && ALONE.load(Relaxed) && (HUSH.swap(false, Relaxed) || !is_theirs_open() && ask(0)) {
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

/// Guette la touche, tant qu'on le garde.
pub struct Guard {
    thread: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Guard {
    pub fn start(window: HWND) -> Guard {
        MENU.store(window.0 as isize, Relaxed);
        let (ok, made) = channel();
        let join = std::thread::spawn(move || unsafe {
            // Ce fil ne fait rien d'autre : il répond toujours tout de suite.
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            let mut m = MSG::default();
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
            let me = GetModuleHandleW(None).ok().map(|m| m.into());
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.unwrap_or_default(), lpszClassName: CLASS, ..Default::default() });
            let mine = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, me, None).unwrap_or_default();
            MINE.store(mine.0 as isize, Relaxed);
            let _ = ok.send(GetCurrentThreadId());
            let mut hook: Option<HHOOK> = None;
            let mut seen = GetTickCount();
            let mut look = |hook: &mut Option<HHOOK>| {
                let now = GetTickCount();
                // Au réveil du PC, Windows a pu oublier ce fil : on se représente.
                let slept = now.wrapping_sub(std::mem::replace(&mut seen, now)) > 5000;
                let full = !OVER.load(Relaxed) && veille::is_full();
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
                dessus::look();
            };
            look(&mut hook);
            SetTimer(Some(mine), LOOK, 250, None);
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                match (m.message, m.wParam.0) {
                    (WM_TIMER, LOOK) => look(&mut hook),
                    (WM_TIMER, CHECK) => {
                        let _ = KillTimer(Some(mine), CHECK);
                        give_up();
                    }
                    _ => drop(DispatchMessageW(&m)),
                }
            }
            let _ = DestroyWindow(mine);
            if let Some(h) = hook {
                let _ = UnhookWindowsHookEx(h);
            }
            WATCHING.store(false, Relaxed);
            dessus::leave();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_stuck_menu() {
        // Il écoute, ou travaille depuis peu, y compris « depuis tout à l'heure plus un ».
        assert!(!is_stuck(0, 5_000_000) && !is_stuck(1_001, 1_000) && !is_stuck(1_001, 1_001) && !is_stuck(1_001, 1_600));
        assert!(is_stuck(1_001, 2_000));
        // Cette horloge repart de zéro tous les quarante-neuf jours.
        assert!(!is_stuck(u32::MAX, 100) && is_stuck(u32::MAX, 900));
    }
}

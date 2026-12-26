//! La touche Windows, quand elle est pressée seule. Les autres touches ne servent qu'à savoir si elle fait partie d'un
//! raccourci : elles passent toutes, telles quelles, et rien n'est gardé.
use super::clavier::{press, Ear, Line, MARK, NOTHING, QUIET};
use super::{dessus, economiseur, menu};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering::Relaxed};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Une fenêtre invisible, sur le même fil : la barre des tâches lui confie les clics du bouton Démarrer.
/// Son nom et ce message sont les mêmes que dans `barre/src/porte.rs`.
const CLASS: PCWSTR = w!("GlassDeskTouche");
const START: u32 = WM_APP + 9;

/// La fenêtre du menu.
pub static LINE: Line = Line::new();
/// Ce qui lui était demandé : 0 pour la touche, 1 pour un clic gauche sur le bouton, 2 pour un clic droit.
static WHAT: AtomicUsize = AtomicUsize::new(0);
/// La touche est-elle enfoncée, depuis quand Windows la répète, et toujours seule ?
static HELD: AtomicBool = AtomicBool::new(false);
static LAST: AtomicU32 = AtomicU32::new(0);
static ALONE: AtomicBool = AtomicBool::new(false);
/// Pressée pendant l'écran de veille : elle le fait partir, et c'est tout.
static HUSH: AtomicBool = AtomicBool::new(false);
/// Essais : ce fil guette-t-il en ce moment ?
pub static WATCHING: AtomicBool = AtomicBool::new(false);

/// Ce que ce fil guette.
pub const EAR: Ear = Ear {
    class: CLASS,
    line: &LINE,
    on_key,
    on_message,
    forget: || HELD.store(false, Relaxed),
    look: |on| {
        WATCHING.store(on, Relaxed);
        dessus::look();
    },
    // Le menu est figé : Windows ouvre le sien à sa place.
    give_up: || theirs(WHAT.load(Relaxed) == 2),
    leave: || {
        WATCHING.store(false, Relaxed);
        dessus::leave();
    },
};

/// Réserve ce raccourci à la fenêtre du menu.
pub fn reserve(h: HWND) {
    if let Err(e) = unsafe { RegisterHotKey(Some(h), 1, MOD_WIN | MOD_NOREPEAT, NOTHING.0 as u32) } {
        crate::journal!("menu Démarrer, raccourci : {e}");
    }
}

/// Alt lève le verrou qui empêche une fenêtre de passer devant. Accompagnée, elle n'ouvre le menu d'aucune application.
pub fn unlock() {
    press(&[(VK_MENU, false), (QUIET, false), (QUIET, true), (VK_MENU, true)]);
}

/// Confie une demande au menu. `false` : il ne peut pas répondre, elle reste à Windows.
fn ask(what: usize) -> bool {
    WHAT.store(what, Relaxed);
    LINE.ask(menu::ASK, what, 400)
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
    #[cfg(feature = "essai")]
    let r = {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let age = || windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(k.time);
        let (a, r) = (age(), key(code, w, l));
        super::clavier::TRACE.lock().push(format!("touche {:x} {} {}: âge {a} puis {} ms, {}", k.vkCode, if w.0 as u32 == WM_KEYDOWN || w.0 as u32 == WM_SYSKEYDOWN { "bas" } else { "haut" }, if k.dwExtraInfo == MARK { "(la nôtre) " } else { "" }, age(), if r.0 == 1 { "gardée" } else { "passée" }));
        r
    };
    #[cfg(not(feature = "essai"))]
    let r = key(code, w, l);
    r
}
unsafe fn key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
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
                        } else if alone && LINE.ready.load(Relaxed) {
                            // Le menu s'ouvrira peut-être dans un instant : qu'il se prépare.
                            LINE.tell(menu::SOON, 0, 0);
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

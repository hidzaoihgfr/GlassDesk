//! Alt + Tab : les touches. Ne comptent que Tab avec Alt puis, tant que le panneau est là, Échap, les flèches, et Alt qui se
//! relâche. Toutes les autres passent, telles quelles, et rien n'est gardé.
use super::bascule::{ASK, GO, QUIT, STEP};
use super::clavier::{plain, press, Ear, Line, MARK, NOTHING, QUIET};
use super::economiseur;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// La fenêtre du panneau.
pub static LINE: Line = Line::new();
/// C'est à nous, depuis le premier Tab jusqu'à ce qu'Alt se relâche.
pub static ON: AtomicBool = AtomicBool::new(false);
/// Cet Alt a servi : en se relâchant, il ne doit pas ouvrir le menu de l'application qui est devant.
static USED: AtomicBool = AtomicBool::new(false);
/// Les touches dont l'appui n'a pas été transmis : leur relâchement ne l'est pas non plus.
static KEPT: AtomicU32 = AtomicU32::new(0);
/// Essais : ce fil guette-t-il en ce moment ?
pub static WATCHING: AtomicBool = AtomicBool::new(false);

const OURS: [VIRTUAL_KEY; 6] = [VK_TAB, VK_ESCAPE, VK_LEFT, VK_RIGHT, VK_UP, VK_DOWN];

/// Ce que ce fil guette.
pub const EAR: Ear = Ear {
    class: w!("GlassDeskAltTab"),
    line: &LINE,
    on_key,
    on_message: plain,
    forget: || {
        ON.store(false, Relaxed);
        USED.store(false, Relaxed);
        KEPT.store(0, Relaxed);
    },
    look: |on| WATCHING.store(on, Relaxed),
    give_up: theirs,
    leave: || WATCHING.store(false, Relaxed),
};

fn held(k: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(k.0 as i32) < 0 }
}
/// Le menu ou la recherche de Windows est ouvert. Il ne laisse personne d'autre passer devant : seul l'Alt + Tab de Windows y arrive.
fn is_theirs_open() -> bool {
    let mut b = [0u16; 32];
    let n = unsafe { GetClassNameW(GetForegroundWindow(), &mut b) }.max(0) as usize;
    b[..n].iter().copied().eq("Windows.UI.Core.CoreWindow".encode_utf16())
}
/// Le panneau ne peut pas répondre : Windows montre le sien, ou change tout de suite de fenêtre si Alt est déjà relâché.
pub fn theirs() {
    ON.store(false, Relaxed);
    USED.store(false, Relaxed);
    if held(VK_MENU) {
        press(&[(VK_TAB, false), (VK_TAB, true)]);
    } else {
        press(&[(VK_LMENU, false), (VK_TAB, false), (VK_TAB, true), (VK_LMENU, true)]);
    }
}

/// `true` : cette touche, pressée à cette heure-là, est pour nous : personne d'autre ne la verra.
fn keep(k: VIRTUAL_KEY, down: bool, alt: bool, pressed: u32) -> bool {
    if matches!(k, VK_MENU | VK_LMENU | VK_RMENU) {
        if down || !USED.swap(false, Relaxed) {
            return false;
        }
        if ON.swap(false, Relaxed) {
            LINE.tell(GO, 0, 0);
        }
        // Le raccourci en dernier : il donne au panneau le droit de choisir qui passe devant.
        press(&[(QUIET, false), (QUIET, true), (NOTHING, false), (NOTHING, true), (k, true)]);
        return true;
    }
    let Some(i) = OURS.iter().position(|o| *o == k) else { return false };
    let bit = 1 << i;
    if !down {
        return KEPT.fetch_and(!bit, Relaxed) & bit != 0;
    }
    let ours = match (k, ON.load(Relaxed)) {
        (VK_TAB, on) if alt => {
            let back = held(VK_SHIFT) as usize;
            // Alt + Maj, pressées seules, changent la langue du clavier : une touche de plus, et Windows n'y pense plus.
            let alone = || if back == 1 { press(&[(QUIET, false), (QUIET, true)]) };
            if on {
                alone();
                LINE.tell(STEP, back, 0)
            } else {
                // Avec Ctrl ou la touche Windows, c'est un autre raccourci : Windows s'en occupe.
                let plain = !held(VK_CONTROL) && !held(VK_LWIN) && !held(VK_RWIN) && !economiseur::is_on() && !is_theirs_open() && !LINE.is_late(pressed);
                if !plain {
                    return false;
                }
                ON.store(true, Relaxed);
                let ours = LINE.ask(ASK, back, 300);
                if ours {
                    USED.store(true, Relaxed);
                    alone();
                } else {
                    ON.store(false, Relaxed);
                }
                ours
            }
        }
        // Tab encore tenu une fois Alt relâché : ses répétitions n'iront pas dans la fenêtre qui arrive.
        (VK_TAB, _) => KEPT.load(Relaxed) & bit != 0,
        (_, false) => false,
        (VK_ESCAPE, _) => {
            ON.store(false, Relaxed);
            LINE.tell(QUIT, 0, 0)
        }
        // Gauche, droite, haut, bas : à la suite de Tab et Maj + Tab.
        _ => LINE.tell(STEP, i, 0),
    };
    if ours {
        KEPT.fetch_or(bit, Relaxed);
    } else {
        KEPT.fetch_and(!bit, Relaxed);
    }
    ours
}

unsafe extern "system" fn on_key(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        let ours = k.dwExtraInfo != MARK && keep(VIRTUAL_KEY(k.vkCode as u16), down, k.flags.contains(LLKHF_ALTDOWN), k.time);
        #[cfg(feature = "essai")]
        super::clavier::noted("alt+tab", w, l, LRESULT(ours as isize));
        if ours {
            return LRESULT(1);
        }
    }
    CallNextHookEx(None, code, w, l)
}

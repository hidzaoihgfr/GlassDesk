//! Met les dossiers de Windows 11 en verre, depuis l'explorateur de fichiers.
//!
//! L'explorateur n'a aucun réglage pour cela. GlassDesk lui fait charger cette bibliothèque, qui laisse passer le flou de Windows derrière
//! toute la fenêtre (`fenetres.rs`), change la liste et le volet en verre quand ils arrivent à l'écran (`peinture.rs`), et habille ce qui
//! est au-dessus (`morceaux.rs`). Éteint, ou si GlassDesk s'arrête, même d'un coup, tout redevient comme Windows l'avait fait.
#![cfg_attr(not(windows), allow(dead_code))]

mod pixels;
#[cfg(windows)]
mod attente;
#[cfg(windows)]
mod fenetres;
#[cfg(windows)]
#[allow(warnings)]
mod liens {
    include!(concat!(env!("OUT_DIR"), "/liens.rs"));
}
#[cfg(windows)]
mod morceaux;
#[cfg(windows)]
mod peinture;
#[cfg(windows)]
mod verre;
#[cfg(windows)]
#[allow(warnings)]
mod winui;
#[cfg(windows)]
pub use entree::*;
#[cfg(windows)]
pub(crate) use entree::{is_on, me, safely};

#[cfg(windows)]
mod entree {
    use crate::liens::*;
    use crate::{attente, fenetres, morceaux, peinture};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
    use windows_core::{w, PCWSTR};

    /// Fenêtre invisible qui reçoit les réglages. Son nom change avec ce que cette bibliothèque sait faire. Le même est écrit dans
    /// `src/win/dossiers.rs`.
    #[cfg(not(feature = "suivante"))]
    const CLASS: PCWSTR = w!("GlassDeskDossiers1");
    #[cfg(feature = "suivante")]
    const CLASS: PCWSTR = w!("GlassDeskDossiers2");
    /// Allumé ou éteint, puis le numéro du programme GlassDesk.
    const SET: u32 = WM_APP + 1;
    /// Un GlassDesk vient de se fermer.
    const GONE: u32 = WM_APP + 2;
    /// Une version plus récente de cette bibliothèque va prendre la place.
    const LEAVE: u32 = WM_APP + 3;
    /// Un regard sur les morceaux vient de finir.
    const SEEN: u32 = WM_APP + 4;
    /// Une fenêtre vient de passer en verre : ses morceaux sont à trouver.
    const SEEK: u32 = WM_APP + 5;
    #[cfg(feature = "essai")]
    const DUMP: u32 = WM_APP + 30;

    /// Une erreur chez nous ne doit jamais emporter l'explorateur : au pire, il manque un peu de verre.
    pub(crate) fn safely(what: impl FnOnce()) {
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(what));
    }
    /// Demandé par GlassDesk.
    static WANTED: AtomicBool = AtomicBool::new(false);
    /// Demandé, possible sur ce Windows, et Windows est en sombre.
    static ON: AtomicBool = AtomicBool::new(false);
    static OWNER: AtomicU32 = AtomicU32::new(0);
    pub(crate) fn is_on() -> bool {
        ON.load(SeqCst)
    }

    pub(crate) fn me() -> HINSTANCE {
        let mut m = HMODULE::default();
        unsafe {
            let _ = GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN, PCWSTR(me as *const () as *const u16), &mut m);
        }
        HINSTANCE(m.0)
    }

    /// Son fil est lancé. Partie, elle peut revenir : la même version, si GlassDesk en reprend une ancienne.
    static IN: AtomicBool = AtomicBool::new(false);
    /// C'est par ici que Windows la fait entrer dans l'explorateur, à la demande de GlassDesk. Ensuite, elle y reste.
    ///
    /// # Safety
    /// Appelée par Windows, comme tout crochet.
    #[no_mangle]
    pub unsafe extern "system" fn entrer(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
        if !IN.swap(true, SeqCst) {
            me();
            #[cfg(feature = "essai")]
            std::panic::set_hook(Box::new(|i| say(&format!("PANIQUE {i}"))));
            std::thread::spawn(|| unsafe { live() });
        }
        CallNextHookEx(None, code, w, l)
    }
    /// Son propre fil : il écoute GlassDesk, et guette les fenêtres qui s'ouvrent.
    unsafe fn live() {
        let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        let Ok(h) = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(me()), None) else { return };
        DOOR.store(h.0 as isize, SeqCst);
        SetWinEventHook(EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW, None, Some(on_event), GetCurrentProcessId(), 0, WINEVENT_OUTOFCONTEXT);
        SetWinEventHook(EVENT_OBJECT_NAMECHANGE, EVENT_OBJECT_NAMECHANGE, None, Some(on_title), GetCurrentProcessId(), 0, WINEVENT_OUTOFCONTEXT);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            DispatchMessageW(&m);
        }
        IN.store(false, SeqCst);
    }
    static DOOR: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
    static TRIES: AtomicU32 = AtomicU32::new(0);
    /// Une fenêtre de dossier change de titre : un autre dossier, ou un autre onglet.
    unsafe extern "system" fn on_title(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
        if object == OBJID_WINDOW.0 && is_on() && fenetres::is_class(h, "CabinetWClass") {
            morceaux::look_again();
        }
    }
    unsafe extern "system" fn on_event(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
        if object != OBJID_WINDOW.0 || h.0.is_null() || !WANTED.load(SeqCst) {
            return;
        }
        if fenetres::is_class(h, "CabinetWClass") {
            safely(refresh);
        } else if is_on() && fenetres::is_class(h, "Shell Preview Extension Host") && fenetres::folder(h).is_some() {
            // D'autres programmes dessinent là, sans se douter du verre.
            fenetres::make_solid(h);
        } else if is_on() && fenetres::is_special(h) {
            fenetres::look_again(h);
        } else if fenetres::is_part(h) {
            attente::meet(h);
            if is_on() {
                glance();
            }
        }
    }
    /// Allume ou éteint, selon ce qui est demandé et ce qui est possible.
    pub(crate) fn refresh() {
        let on = WANTED.load(SeqCst) && fenetres::is_dark() && peinture::settle();
        ON.store(on, SeqCst);
        fenetres::tell_all();
        if on {
            morceaux::stay();
            morceaux::look_again();
            glance();
        } else {
            morceaux::give_all();
        }
    }
    /// Cherche les morceaux des fenêtres qui viennent de s'ouvrir, jusqu'à les avoir tous.
    fn glance() {
        TRIES.store(0, SeqCst);
        // La toute première fenêtre est à trouver. Les suivantes s'annoncent d'elles-mêmes : ce n'est plus qu'une vérification.
        let wait = if morceaux::follows() && attente::variant() == 0 { 2500 } else { 15 };
        let _ = unsafe { SetTimer(Some(HWND(DOOR.load(SeqCst) as *mut _)), 1, wait, None) };
    }

    unsafe extern "system" fn on_message(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
        match msg {
            SET => {
                WANTED.store(wp.0 != 0, SeqCst);
                let owner = lp.0 as u32;
                if OWNER.swap(owner, SeqCst) != owner {
                    watch(h, owner);
                }
                safely(refresh);
            }
            GONE if OWNER.load(SeqCst) == lp.0 as u32 => {
                OWNER.store(0, SeqCst);
                WANTED.store(false, SeqCst);
                safely(refresh);
            }
            GONE => {}
            // Windows passe du sombre au clair, ou l'inverse.
            WM_SETTINGCHANGE => safely(refresh),
            LEAVE => {
                WANTED.store(false, SeqCst);
                safely(refresh);
                morceaux::leave();
                DOOR.store(0, SeqCst);
                let _ = DestroyWindow(h);
                PostQuitMessage(0);
            }
            WM_TIMER => {
                let _ = KillTimer(Some(h), 1);
                if is_on() && (attente::variant() > 0 && fenetres::parts() > 0 || morceaux::known() < fenetres::parts()) {
                    safely(|| {
                        if !morceaux::glance(h, SEEN) {
                            let _ = SetTimer(Some(h), 1, 200, None);
                        }
                    });
                }
            }
            // Il en manque encore ? Windows n'a pas toujours fini de les dessiner.
            SEEN if attente::variant() > 0 => {
                let _ = SetTimer(Some(h), 1, 20, None);
            }
            SEEN => {
                const LATER: [u32; 8] = [60, 90, 120, 180, 300, 500, 900, 1500];
                let n = TRIES.fetch_add(1, SeqCst) as usize;
                if is_on() && n < if morceaux::follows() { 1 } else { LATER.len() } && morceaux::known() < fenetres::parts() {
                    let _ = SetTimer(Some(h), 1, LATER[n], None);
                }
            }
            SEEK => glance(),
            #[cfg(feature = "essai")]
            DUMP => morceaux::dump_all(),
            _ => return DefWindowProcW(h, msg, wp, lp),
        }
        LRESULT(1)
    }
    /// Un réglage de Windows a changé : une fenêtre de dossier l'a appris, et le dit ici.
    pub(crate) fn hint() {
        let h = DOOR.load(SeqCst);
        if h != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), WM_SETTINGCHANGE, WPARAM(0), LPARAM(0)) };
        }
    }
    pub(crate) fn seek() {
        let h = DOOR.load(SeqCst);
        if h != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), SEEK, WPARAM(0), LPARAM(0)) };
        }
    }
    /// Demande à Windows de prévenir quand GlassDesk se ferme.
    unsafe fn watch(h: HWND, pid: u32) {
        unsafe extern "system" fn gone(at: *mut c_void, _: bool) {
            let (h, pid) = *Box::from_raw(at as *mut (isize, u32));
            let _ = PostMessageW(Some(HWND(h as *mut _)), GONE, WPARAM(0), LPARAM(pid as isize));
        }
        if pid == 0 {
            return;
        }
        let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
            // Déjà parti.
            let _ = PostMessageW(Some(h), GONE, WPARAM(0), LPARAM(pid as isize));
            return;
        };
        let mut wait = HANDLE::default();
        let at = Box::into_raw(Box::new((h.0 as isize, pid)));
        if RegisterWaitForSingleObject(&mut wait, p, Some(gone), Some(at as *const _), INFINITE, WT_EXECUTEONLYONCE).is_err() {
            drop(Box::from_raw(at));
            let _ = CloseHandle(p);
        }
    }

    /// Essais : note quelque chose.
    #[cfg(feature = "essai")]
    pub(crate) fn say(t: &str) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open("C:\\Users\\Public\\glassdesk-dossiers.txt") {
            let _ = f.write_all(format!("{t}\r\n").as_bytes());
        }
    }
}
#[cfg(all(windows, feature = "essai"))]
pub(crate) use entree::say;
#[cfg(windows)]
pub(crate) use entree::{hint, seek};

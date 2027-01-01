//! Les dossiers, vus de GlassDesk : fait entrer `dossiers.dll` dans chaque programme qui montre une fenêtre de dossier, puis lui envoie
//! les réglages. Le plus souvent, c'est l'explorateur de la barre des tâches ; parfois, Windows en ouvre un autre, à part.
use super::{barre, wide};
use crate::app::Shared;
use anyhow::{bail, Context, Result};
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{s, w, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::System::Threading::{GetCurrentThreadId, GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Les mêmes que dans `dossiers/src/lib.rs` : la fenêtre invisible qui reçoit les réglages, et ce qu'on lui dit.
const CLASS: PCWSTR = w!("GlassDeskDossiers1");
const SET: u32 = WM_APP + 1;
/// Celles des versions d'avant, et de quoi leur demander de céder la place.
const OLD: [PCWSTR; 0] = [];
const LEAVE: u32 = WM_APP + 3;

#[cfg(dossiers)]
const LIBRARY: &[u8] = include_bytes!("../../dossiers/dossiers.dll");
#[cfg(not(dossiers))]
const LIBRARY: &[u8] = &[];
pub fn library() -> Result<PathBuf> {
    barre::shelve("dossiers", LIBRARY)
}

/// Là où un programme reçoit nos réglages, s'il a la bibliothèque.
fn doors(class: PCWSTR) -> HashMap<u32, isize> {
    let (mut all, mut last, mut seen) = (HashMap::new(), None, 0);
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, class, None) } {
        if h.is_invalid() || seen > 200 {
            break;
        }
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
        all.insert(pid, h.0 as isize);
        (last, seen) = (Some(h), seen + 1);
    }
    all
}
/// Les programmes qui montrent des dossiers, ou vont le faire, et un de leurs fils.
pub fn hosts() -> HashMap<u32, u32> {
    unsafe extern "system" fn one(h: HWND, to: LPARAM) -> BOOL {
        let (mut b, mut pid) = ([0u16; 32], 0);
        GetClassNameW(h, &mut b);
        if super::text(&b) == "CabinetWClass" {
            let thread = GetWindowThreadProcessId(h, Some(&mut pid));
            (*(to.0 as *mut HashMap<u32, u32>)).insert(pid, thread);
        }
        true.into()
    }
    let mut all = HashMap::new();
    let _ = unsafe { EnumWindows(Some(one), LPARAM(&mut all as *mut _ as isize)) };
    // L'explorateur de la barre aussi, d'avance : ses dossiers s'ouvriront déjà en verre.
    if barre::is_drawn() {
        if let Ok(h) = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) } {
            let mut pid = 0;
            let thread = unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            all.entry(pid).or_insert(thread);
        }
    }
    all.remove(&0);
    all
}
/// Fait entrer la bibliothèque dans le programme de ce fil. Windows s'en charge dès que ce fil reçoit un message.
fn enter(library: &Path, pid: u32, thread: u32) -> Result<()> {
    let path = wide(&library.to_string_lossy());
    unsafe {
        let m = LoadLibraryW(PCWSTR(path.as_ptr()))?;
        let f = GetProcAddress(m, s!("entrer")).context("bibliothèque incomplète")?;
        let f: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT = std::mem::transmute(f);
        let hook = SetWindowsHookExW(WH_GETMESSAGE, Some(f), Some(m.into()), thread)?;
        let from = Instant::now();
        let mut ok = false;
        while !ok && from.elapsed() < Duration::from_secs(2) {
            let _ = PostThreadMessageW(thread, WM_NULL, WPARAM(0), LPARAM(0));
            std::thread::sleep(Duration::from_millis(8));
            ok = doors(CLASS).contains_key(&pid);
        }
        let _ = UnhookWindowsHookEx(hook);
        if !ok {
            bail!("l'explorateur n'a pas répondu");
        }
    }
    Ok(())
}
fn tell(door: isize, msg: u32, on: bool) -> bool {
    unsafe { SendMessageTimeoutW(HWND(door as *mut _), msg, WPARAM(on as usize), LPARAM(std::process::id() as isize), SMTO_ABORTIFHUNG, 2000, None) }.0 != 0
}

/// Windows est-il en sombre ? La bibliothèque n'habille que dans ce cas : elle doit savoir quand cela change.
fn is_dark() -> bool {
    let (mut v, mut n) = (1u32, 4u32);
    let r = unsafe { RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n)) };
    r.is_ok() && v == 0
}

/// De quoi savoir comment ce programme a fini.
struct Watch(HANDLE);
impl Watch {
    fn new(pid: u32) -> Option<Watch> {
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok().map(Watch)
    }
    /// S'est-il arrêté sur une erreur, plutôt que fermé ou relancé ?
    fn fell(&self) -> bool {
        let mut code = 0;
        unsafe { GetExitCodeProcess(self.0, &mut code) }.is_ok() && is_fall(code)
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}
/// Les erreurs de Windows commencent toutes ainsi. Les codes d'un arrêt ordinaire, ou demandé, sont petits.
fn is_fall(code: u32) -> bool {
    code >> 28 == 0xC
}

/// Ce qui a déjà été fait avec chaque programme.
#[derive(Default)]
struct Known {
    times: u32,
    /// Allumé ou éteint, et Windows en sombre ou en clair.
    said: Option<(bool, bool)>,
    watch: Option<Watch>,
}
#[derive(Default)]
struct Tried {
    all: HashMap<u32, Known>,
    /// Quand l'explorateur est tombé, la bibliothèque dedans.
    falls: Vec<Instant>,
}
impl Tried {
    /// L'explorateur est tombé deux fois en peu de temps : une version de Windows que cette bibliothèque ne connaît pas, peut-être. Mieux
    /// vaut des dossiers ordinaires qu'un explorateur qui tombe.
    fn is_harmful(&mut self) -> bool {
        self.falls.retain(|t| t.elapsed() < Duration::from_secs(20 * 60));
        self.falls.len() >= 2
    }
    /// Une vérification. Renvoie le temps à attendre avant la suivante, sauf si une fenêtre s'ouvre d'ici là.
    fn step(&mut self, on: bool) -> Duration {
        let hosts = hosts();
        let old: Vec<isize> = OLD.iter().flat_map(|c| doors(*c).into_values()).collect();
        if !old.is_empty() {
            for d in old {
                tell(d, LEAVE, false);
            }
            return Duration::from_millis(150);
        }
        let mut doors = doors(CLASS);
        let falls = &mut self.falls;
        self.all.retain(|p, k| {
            let here = hosts.contains_key(p) || doors.contains_key(p);
            if !here && k.said.is_some_and(|s| s.0) && k.watch.as_ref().is_some_and(|w| w.fell()) {
                crate::journal!("dossiers : l'explorateur est tombé ({p})");
                falls.push(Instant::now());
            }
            here
        });
        let now = (on, is_dark());
        if on {
            for (pid, thread) in &hosts {
                let k = self.all.entry(*pid).or_default();
                if doors.contains_key(pid) || k.times >= 3 {
                    continue;
                }
                k.times += 1;
                match library().and_then(|l| enter(&l, *pid, *thread)) {
                    Ok(()) => k.said = None,
                    Err(e) if k.times == 3 => crate::journal!("dossiers : {e:#}"),
                    Err(_) => {}
                }
            }
            doors = self::doors(CLASS);
        }
        for (pid, d) in doors {
            let k = self.all.entry(pid).or_default();
            k.watch = k.watch.take().or_else(|| Watch::new(pid));
            if k.said != Some(now) && tell(d, SET, on) {
                if k.said.map(|s| s.0) != Some(on) && (k.said.is_some() || on) {
                    crate::journal!("dossiers {} ({pid})", if on { "en verre" } else { "de Windows" });
                }
                k.said = Some(now);
            }
        }
        // Le premier essai rate parfois, quand l'explorateur vient de démarrer.
        if on && self.all.iter().any(|(p, k)| hosts.contains_key(p) && k.said.is_none() && k.times < 3) { Duration::from_secs(1) } else { Duration::from_secs(5) }
    }
}

thread_local!(static WOKEN: Cell<bool> = const { Cell::new(false) });
/// Une fenêtre se montre ou passe devant : est-ce un dossier ?
unsafe extern "system" fn on_show(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 {
        let mut b = [0u16; 32];
        GetClassNameW(h, &mut b);
        if super::text(&b) == "CabinetWClass" {
            WOKEN.set(true);
        }
    }
}
/// Un réglage a changé.
const LOOK: u32 = WM_APP + 1;
/// Attend une fenêtre, un réglage ou ce délai. `false` : GlassDesk se ferme.
fn doze(most: Duration) -> bool {
    let end = Instant::now() + most;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        let mut m = MSG::default();
        unsafe {
            MsgWaitForMultipleObjectsEx(None, left.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                match m.message {
                    WM_QUIT => return false,
                    LOOK => WOKEN.set(true),
                    _ => drop(DispatchMessageW(&m)),
                }
            }
        }
        if WOKEN.take() || left.is_zero() {
            return true;
        }
    }
}

/// Garde les dossiers en verre, même quand l'explorateur redémarre.
pub struct Keeper {
    thread: u32,
    gone: Receiver<()>,
}
impl Keeper {
    pub fn start(shared: Arc<Shared>) -> Keeper {
        let ((name, named), (left, gone)) = (channel(), channel());
        std::thread::spawn(move || {
            // De quoi recevoir des messages, avant que quiconque en envoie.
            let _ = unsafe { PeekMessageW(&mut MSG::default(), None, WM_USER, WM_USER, PM_NOREMOVE) };
            let _ = name.send(unsafe { GetCurrentThreadId() });
            let hooks = [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW), (EVENT_OBJECT_UNCLOAKED, EVENT_OBJECT_UNCLOAKED)]
                .map(|(a, b)| unsafe { SetWinEventHook(a, b, None, Some(on_show), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) });
            let mut t = Tried::default();
            loop {
                let on = shared.config.lock().folders;
                let wait = t.step(on);
                if on && t.is_harmful() {
                    crate::journal!("dossiers : éteints, l'explorateur est tombé deux fois");
                    let mut c = shared.config.lock();
                    c.folders = false;
                    c.save();
                    t.falls.clear();
                    continue;
                }
                if !doze(wait) {
                    break;
                }
            }
            for h in hooks {
                let _ = unsafe { UnhookWinEvent(h) };
            }
            t.step(false);
            let _ = left.send(());
        });
        Keeper { thread: named.recv().unwrap_or(0), gone }
    }
    pub fn refresh(&self) {
        let _ = unsafe { PostThreadMessageW(self.thread, LOOK, WPARAM(0), LPARAM(0)) };
    }
}
impl Drop for Keeper {
    fn drop(&mut self) {
        let _ = unsafe { PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0)) };
        let _ = self.gone.recv_timeout(Duration::from_secs(3));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_fall_from_a_goodbye() {
        // Accès interdit, protection de Windows, pile pleine.
        assert!([0xC000_0005, 0xC000_0409, 0xC000_00FD].into_iter().all(is_fall));
        // Fermé, relancé par nous, arrêté par le gestionnaire des tâches, ou encore ouvert.
        assert!(![0, 1, 2, 259, 0x4001_0004].into_iter().any(is_fall));
    }
    #[test]
    fn two_falls_are_enough() {
        let mut t = Tried::default();
        t.falls.push(Instant::now());
        assert!(!t.is_harmful());
        t.falls.push(Instant::now());
        assert!(t.is_harmful());
    }
}

#[cfg(feature = "essai")]
pub fn is_in(pid: u32) -> bool {
    doors(CLASS).contains_key(&pid)
}
#[cfg(feature = "essai")]
pub fn is_next_in(pid: u32) -> bool {
    doors(w!("GlassDeskDossiers2")).contains_key(&pid)
}
/// Fait entrer la version d'après, et l'allume.
#[cfg(feature = "essai")]
pub fn enter_next(library: &Path, h: HWND) -> Result<()> {
    let mut pid = 0;
    let thread = unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    // Elle ne s'annonce pas sous le nom attendu : ce n'est pas une erreur.
    let _ = enter(library, pid, thread);
    for d in doors(w!("GlassDeskDossiers2")).into_values() {
        tell(d, SET, true);
    }
    Ok(())
}
/// Demande à la bibliothèque de céder sa place, comme le fera la version d'après.
#[cfg(feature = "essai")]
pub fn give_way() {
    for d in doors(CLASS).into_values() {
        tell(d, LEAVE, false);
    }
}

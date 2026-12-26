//! Les notifications et le panneau de l'heure, vus de GlassDesk : charge la même bibliothèque que pour la barre dans le programme de
//! Windows qui les dessine.
use super::{barre, wide};
use crate::app::Shared;
use anyhow::{Context, Result};
use std::cell::Cell;
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::System::Threading::{GetCurrentProcess, GetCurrentThreadId, OpenProcess, PROCESS_DUP_HANDLE, PROCESS_SYNCHRONIZE};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Les mêmes que dans `barre/src/panneaux.rs` : la fenêtre invisible qui reçoit les réglages, et ce qu'on lui dit.
const CLASS: PCWSTR = w!("GlassDeskPanneaux1");
const SET: u32 = WM_APP + 1;

/// Lire et exécuter un fichier, tels que Windows les nomme : FILE_GENERIC_READ et FILE_GENERIC_EXECUTE.
const READ_AND_RUN: u32 = 0x0012_0089 | 0x0012_00A0;

/// Le programme de Windows qui les dessine, s'il est ouvert dans cette session.
pub fn host() -> Option<u32> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    use windows::Win32::System::RemoteDesktop::ProcessIdToSessionId;
    let session = |pid| {
        let mut s = 0;
        unsafe { ProcessIdToSessionId(pid, &mut s) }.is_ok().then_some(s)
    };
    let mine = session(std::process::id());
    unsafe {
        let s = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let (mut found, mut more) = (None, Process32FirstW(s, &mut e).is_ok());
        while more && found.is_none() {
            if super::text(&e.szExeFile).eq_ignore_ascii_case("ShellExperienceHost.exe") && session(e.th32ProcessID) == mine {
                found = Some(e.th32ProcessID);
            }
            more = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
        found
    }
}

/// Ce programme vit enfermé, comme une application du Store : sans cette permission, il ne peut pas lire ce fichier.
pub fn share(path: &Path) -> Result<()> {
    let name = wide(&path.to_string_lossy());
    let name = PCWSTR(name.as_ptr());
    unsafe {
        let (mut old, mut all) = (std::ptr::null_mut::<ACL>(), PSECURITY_DESCRIPTOR::default());
        GetNamedSecurityInfoW(name, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, None, None, Some(&mut old), None, &mut all).ok().context("permissions illisibles")?;
        // Toutes les applications enfermées, puis celles qui le sont encore plus.
        let mut sids = [PSID::default(); 2];
        ConvertStringSidToSidW(windows::core::w!("S-1-15-2-1"), &mut sids[0])?;
        ConvertStringSidToSidW(windows::core::w!("S-1-15-2-2"), &mut sids[1])?;
        let more = sids.map(|s| EXPLICIT_ACCESS_W {
            grfAccessPermissions: READ_AND_RUN,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: NO_INHERITANCE,
            Trustee: TRUSTEE_W { TrusteeForm: TRUSTEE_IS_SID, TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP, ptstrName: PWSTR(s.0 as *mut u16), ..Default::default() },
        });
        let mut new = std::ptr::null_mut::<ACL>();
        let r = SetEntriesInAclW(Some(&more), Some(old), &mut new).ok().and_then(|_| SetNamedSecurityInfoW(name, SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, None, None, Some(new), None).ok());
        for p in [all.0, sids[0].0, sids[1].0, new as *mut _] {
            LocalFree(Some(HLOCAL(p)));
        }
        r.context("permissions refusées")
    }
}

/// Là où ces panneaux reçoivent leurs réglages. Vide : la bibliothèque n'y est pas encore.
fn doors() -> Vec<isize> {
    let (mut v, mut last) = (vec![], None);
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, CLASS, None) } {
        if h.is_invalid() || v.contains(&(h.0 as isize)) {
            break;
        }
        v.push(h.0 as isize);
        last = Some(h);
    }
    v
}

/// Enfermé, ce programme ne peut pas surveiller GlassDesk lui-même. On lui donne de quoi : il saura ainsi quand GlassDesk s'arrête,
/// même d'un coup, et rendra ces panneaux à Windows.
fn leash(pid: u32) -> isize {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_DUP_HANDLE, false, pid) else { return 0 };
        let mut h = HANDLE::default();
        let ok = DuplicateHandle(GetCurrentProcess(), GetCurrentProcess(), p, &mut h, PROCESS_SYNCHRONIZE.0, false, DUPLICATE_HANDLE_OPTIONS(0));
        let _ = CloseHandle(p);
        ok.map_or(0, |_| h.0 as isize)
    }
}

thread_local! {
    /// Ce programme vient de montrer quelque chose.
    static WOKEN: Cell<bool> = const { Cell::new(false) };
    /// La dernière fois.
    static SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
}
/// Une fenêtre se prépare, passe devant ou se montre. Ce programme dort presque toujours, et personne ne peut y entrer pendant ce
/// temps : c'est à son réveil, juste avant qu'il montre une notification ou le panneau, que GlassDesk l'habille.
unsafe extern "system" fn on_show(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && is_theirs(h) {
        WOKEN.set(true);
        SINCE.set(Some(Instant::now()));
    }
}
/// Cette fenêtre est-elle à ce programme ?
fn is_theirs(h: HWND) -> bool {
    let mut n = [0u16; 32];
    unsafe { GetClassNameW(h, &mut n) };
    if super::text(&n) != "Windows.UI.Core.CoreWindow" {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    host() == Some(pid)
}

const CALM: Duration = Duration::from_secs(20);

/// Ce qui a déjà été fait avec ce programme.
#[derive(Default)]
struct Tried {
    pid: u32,
    times: u32,
    leash: isize,
    /// La bibliothèque vient d'entrer, et va s'annoncer.
    inside: Option<Instant>,
    /// La dernière chose dite, et à qui.
    said: Option<bool>,
    told: Vec<isize>,
}
impl Tried {
    /// Une vérification. Renvoie le temps à attendre avant la suivante, sauf si ce programme se réveille d'ici là.
    fn step(&mut self, on: bool) -> Duration {
        // Tout juste réveillé, il met un moment à répondre. Endormi, inutile d'insister.
        let soon = if SINCE.get().is_some_and(|t| t.elapsed() < Duration::from_secs(4)) { Duration::from_millis(25) } else { CALM };
        let Some(pid) = host() else { return soon };
        if self.pid != pid {
            *self = Tried { pid, ..Default::default() };
        }
        let doors = doors();
        if doors.is_empty() {
            if !on || self.times >= 3 {
                return CALM;
            }
            if self.inside.is_some_and(|t| t.elapsed() < Duration::from_secs(3)) {
                return Duration::from_millis(100);
            }
            if self.leash == 0 {
                self.leash = leash(pid);
            }
            let r = barre::library().and_then(|l| share(&l).and_then(|_| barre::attach(pid, &l, &format!("1,{}", self.leash))));
            return match r {
                Ok(false) => soon,
                Ok(true) => {
                    self.times += 1;
                    self.inside = Some(Instant::now());
                    Duration::from_millis(100)
                }
                Err(e) => {
                    self.times += 1;
                    if self.times >= 3 {
                        crate::journal!("notifications : {e:#}");
                    }
                    Duration::from_secs(3)
                }
            };
        }
        (self.times, self.inside) = (0, None);
        if self.leash == 0 {
            self.leash = leash(pid);
        }
        if self.said != Some(on) {
            crate::journal!("notifications {}", if on { "en verre" } else { "de Windows" });
        }
        for d in doors.iter().filter(|d| self.said != Some(on) || !self.told.contains(d)) {
            // Endormi, il l'apprendra en se réveillant.
            let _ = unsafe { PostMessageW(Some(HWND(*d as *mut _)), SET, WPARAM(on as usize), LPARAM(self.leash)) };
        }
        (self.said, self.told) = (Some(on), doors);
        CALM
    }
}

/// Un réglage a changé.
const LOOK: u32 = WM_APP + 1;
/// Attend un réveil, un réglage ou ce délai. `false` : GlassDesk se ferme.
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

/// Garde ces panneaux habillés, même quand Windows relance le programme qui les dessine.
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
            // Rares, et les premiers à annoncer un réveil.
            let hooks = [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)]
                .map(|(a, b)| unsafe { SetWinEventHook(a, b, None, Some(on_show), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) });
            let mut t = Tried::default();
            loop {
                let on = shared.config.lock().toasts;
                if !doze(t.step(on)) {
                    break;
                }
            }
            for h in hooks {
                let _ = unsafe { UnhookWinEvent(h) };
            }
            if !doors().is_empty() {
                t.step(false);
            }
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
        // Endormi, le programme de Windows ferait attendre : tant pis, il s'en apercevra tout seul.
        let _ = self.gone.recv_timeout(Duration::from_secs(2));
    }
}

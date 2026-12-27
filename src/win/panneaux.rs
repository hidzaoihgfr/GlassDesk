//! Les notifications, le panneau de l'heure, et celui du son et du Wi-Fi, vus de GlassDesk : charge la même bibliothèque que pour la
//! barre dans les programmes de Windows qui les dessinent.
use super::{barre, wide};
use crate::app::Shared;
use crate::config::Config;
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
const CLASS: PCWSTR = w!("GlassDeskPanneaux3");
const SET: u32 = WM_APP + 1;
/// Celles des versions d'avant, et de quoi leur demander de céder la place : Windows n'en écoute qu'une à la fois.
const OLD: [PCWSTR; 2] = [w!("GlassDeskPanneaux2"), w!("GlassDeskPanneaux1")];
const LEAVE: u32 = WM_APP + 3;

/// Lire et exécuter un fichier, tels que Windows les nomme : FILE_GENERIC_READ et FILE_GENERIC_EXECUTE.
const READ_AND_RUN: u32 = 0x0012_0089 | 0x0012_00A0;

/// Un programme de Windows qui dessine des panneaux.
pub struct Host {
    pub file: &'static str,
    /// Ses fenêtres.
    windows: &'static str,
    /// Dans le journal.
    name: &'static str,
    /// Ce qui doit y être en verre : 1 pour les notifications et le panneau de l'heure, 2 pour celui du son et du Wi-Fi.
    wants: fn(&Config) -> u8,
    /// Combien de fois de suite il peut ne pas répondre. Ensuite, GlassDesk attend qu'il montre quelque chose.
    patience: u32,
}
/// Il dort presque toujours. Avant la version 24H2 de Windows 11, il dessine aussi le son et le Wi-Fi.
pub static TOASTS: Host = Host { file: "ShellExperienceHost.exe", windows: "Windows.UI.Core.CoreWindow", name: "notifications", wants: |c| if c.toasts || older() { c.toasts as u8 | (c.quick as u8) << 1 } else { 0 }, patience: 1 };
/// Celui-ci est toujours éveillé, mais ne prépare son panneau qu'à la première ouverture.
pub static QUICK: Host = Host { file: "ShellHost.exe", windows: "ControlCenterWindow", name: "son et Wi-Fi", wants: |c| (c.quick as u8) << 1, patience: 15 };

/// Un Windows 11 d'avant la version 24H2 ?
fn older() -> bool {
    static OLDER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OLDER.get_or_init(|| {
        let mut v = windows::Win32::System::SystemInformation::OSVERSIONINFOW { dwOSVersionInfoSize: std::mem::size_of::<windows::Win32::System::SystemInformation::OSVERSIONINFOW>() as u32, ..Default::default() };
        let _ = unsafe { windows::Wdk::System::SystemServices::RtlGetVersion(&mut v) };
        v.dwBuildNumber < 26100
    })
}

/// Ce programme, s'il est ouvert dans cette session.
pub fn host(file: &str) -> Option<u32> {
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
            if super::text(&e.szExeFile).eq_ignore_ascii_case(file) && session(e.th32ProcessID) == mine {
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

/// Demande à la bibliothèque de quitter ce programme, comme le fera la version d'après.
#[cfg(feature = "essai")]
pub fn give_way(pid: u32) {
    for d in doors(CLASS, pid) {
        let _ = unsafe { PostMessageW(Some(HWND(d as *mut _)), LEAVE, WPARAM(0), LPARAM(0)) };
    }
}
#[cfg(feature = "essai")]
pub fn is_next_loaded(pid: u32) -> bool {
    !doors(w!("GlassDeskPanneaux4"), pid).is_empty()
}
/// Là où ce programme reçoit nos réglages. Vide : cette version de la bibliothèque n'y est pas.
fn doors(class: PCWSTR, pid: u32) -> Vec<isize> {
    let (mut v, mut seen, mut last) = (vec![], 0, None);
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, class, None) } {
        if h.is_invalid() || seen > 200 {
            break;
        }
        let mut p = 0;
        unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
        if p == pid {
            v.push(h.0 as isize);
        }
        (seen, last) = (seen + 1, Some(h));
    }
    v
}

/// Le programme de cette fenêtre dort-il ? Éveillé, il répond aussitôt.
fn is_asleep(d: isize) -> bool {
    unsafe { SendMessageTimeoutW(HWND(d as *mut _), WM_NULL, WPARAM(0), LPARAM(0), SMTO_NORMAL, 250, None) }.0 == 0
}
fn close(pid: u32) -> bool {
    use windows::Win32::System::Threading::{TerminateProcess, PROCESS_TERMINATE};
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_TERMINATE, false, pid) else { return false };
        let ok = TerminateProcess(p, 0).is_ok();
        let _ = CloseHandle(p);
        ok
    }
}

/// Enfermés, certains de ces programmes ne peuvent pas surveiller GlassDesk eux-mêmes. On leur donne de quoi : ils sauront ainsi quand GlassDesk
/// s'arrête, même d'un coup, et rendront ces panneaux à Windows.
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
    /// Celui que ce fil surveille.
    static THEIRS: Cell<Option<&'static Host>> = const { Cell::new(None) };
}
/// Une fenêtre se prépare, passe devant ou se montre. Un programme qui dort ne laisse entrer personne, et celui qui n'a encore rien
/// montré n'est pas prêt : c'est à cet instant, juste avant qu'on voie quoi que ce soit, que GlassDesk l'habille.
unsafe extern "system" fn on_show(_: HWINEVENTHOOK, _: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 && is_theirs(h) {
        WOKEN.set(true);
        SINCE.set(Some(Instant::now()));
    }
}
/// Cette fenêtre est-elle à ce programme ?
fn is_theirs(h: HWND) -> bool {
    let Some(theirs) = THEIRS.get() else { return false };
    let mut n = [0u16; 32];
    unsafe { GetClassNameW(h, &mut n) };
    if super::text(&n) != theirs.windows {
        return false;
    }
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    host(theirs.file) == Some(pid)
}

const CALM: Duration = Duration::from_secs(20);

/// Ce qui a déjà été fait avec ce programme.
#[derive(Default)]
struct Tried {
    pid: u32,
    times: u32,
    leash: isize,
    /// La demande d'entrée a été acceptée. La bibliothèque va s'annoncer.
    inside: Option<Instant>,
    /// Combien de fois de suite il n'a pas répondu.
    deaf: u32,
    /// Combien de fois la bibliothèque d'avant a été priée de partir.
    asked: u32,
    /// Ce programme endormi vient d'être fermé.
    closed: bool,
    /// La dernière chose dite, et à qui.
    said: Option<u8>,
    told: Vec<isize>,
}
impl Tried {
    /// Une vérification. Renvoie le temps à attendre avant la suivante, sauf si ce programme se réveille d'ici là.
    fn step(&mut self, who: &Host, on: u8) -> Duration {
        // Tout juste réveillé, il met un moment à répondre. Endormi, inutile d'insister.
        let fresh = SINCE.get().is_some_and(|t| t.elapsed() < Duration::from_secs(4));
        let soon = if fresh { Duration::from_millis(25) } else { CALM };
        let Some(pid) = host(who.file) else { return soon };
        if self.pid != pid {
            *self = Tried { pid, ..Default::default() };
        }
        // Une bibliothèque d'avant y est encore : elle s'en va d'abord. Endormi, il le fera en se réveillant.
        let old: Vec<isize> = OLD.iter().flat_map(|c| doors(*c, pid)).collect();
        if !old.is_empty() {
            // Endormi avec la version 0.9.0 ou une plus ancienne, il s'arrêterait net en se réveillant, et la première ouverture serait
            // perdue. Autant le fermer pendant son sommeil : Windows le relance dès qu'il en a besoin, et rien n'était à l'écran.
            if !self.closed && old.iter().all(|d| is_asleep(*d)) {
                self.closed = close(pid);
                return Duration::from_millis(300);
            }
            for d in old {
                let _ = unsafe { PostMessageW(Some(HWND(d as *mut _)), LEAVE, WPARAM(0), LPARAM(0)) };
            }
            self.asked += 1;
            return if self.asked < 10 { soon.min(Duration::from_millis(300)) } else { soon };
        }
        self.asked = 0;
        let doors = doors(CLASS, pid);
        if doors.is_empty() {
            if let Some(t) = self.inside {
                // Demandée à l'instant, ou gardée par Windows jusqu'à ce réveil : elle va s'annoncer. Si le réglage a été éteint entre-temps,
                // elle ne le sait pas encore : autant le lui dire vite.
                if SINCE.get().map_or(t, |s| s.max(t)).elapsed() < Duration::from_secs(3) {
                    return Duration::from_millis(if on == 0 { 15 } else { 100 });
                }
                // Tant que ce programme n'a rien montré, Windows garde la demande : une de plus n'avancerait à rien.
                if !fresh {
                    return CALM;
                }
            }
            if on == 0 || self.times >= 3 {
                return CALM;
            }
            // Il a déjà fait la sourde oreille, deux secondes durant, et ne s'est pas réveillé depuis : le lui redemander ferait seulement
            // manquer son réveil.
            if self.deaf >= who.patience && !fresh {
                return CALM;
            }
            if self.leash == 0 {
                self.leash = leash(pid);
            }
            let r = barre::library().and_then(|l| share(&l).and_then(|_| barre::attach(pid, &l, &format!("{on},{}", self.leash))));
            self.deaf = if matches!(r, Ok(false)) { self.deaf + 1 } else { 0 };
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
                        crate::journal!("{} : {e:#}", who.name);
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
            crate::journal!("{} {}", who.name, if on != 0 { "en verre" } else { "de Windows" });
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
    pub fn start(shared: Arc<Shared>, who: &'static Host) -> Keeper {
        let ((name, named), (left, gone)) = (channel(), channel());
        std::thread::spawn(move || {
            // De quoi recevoir des messages, avant que quiconque en envoie.
            let _ = unsafe { PeekMessageW(&mut MSG::default(), None, WM_USER, WM_USER, PM_NOREMOVE) };
            let _ = name.send(unsafe { GetCurrentThreadId() });
            THEIRS.set(Some(who));
            // Rares, et les premiers à annoncer un réveil.
            let hooks = [(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND), (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED)]
                .map(|(a, b)| unsafe { SetWinEventHook(a, b, None, Some(on_show), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS) });
            let mut t = Tried::default();
            loop {
                let on = (who.wants)(&shared.config.lock());
                if !doze(t.step(who, on)) {
                    break;
                }
            }
            for h in hooks {
                let _ = unsafe { UnhookWinEvent(h) };
            }
            if host(who.file).is_some_and(|p| !doors(CLASS, p).is_empty()) {
                t.step(who, 0);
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

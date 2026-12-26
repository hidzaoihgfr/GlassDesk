//! Les notifications et le panneau de l'heure, vus de GlassDesk : charge la même bibliothèque que pour la barre dans le programme de
//! Windows qui les dessine.
use super::{barre, wide};
use crate::app::Shared;
use anyhow::{Context, Result};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;
use windows::core::{w, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;
use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE, PROCESS_SYNCHRONIZE};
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

/// Ce qui a déjà été fait avec ce programme.
#[derive(Default)]
struct Tried {
    pid: u32,
    times: u32,
    leash: isize,
    /// La dernière chose dite, et à qui.
    said: Option<(bool, Vec<isize>)>,
}
impl Tried {
    /// Une vérification. Renvoie le temps à attendre avant la suivante.
    fn step(&mut self, on: bool) -> Duration {
        let calm = Duration::from_secs(3);
        let Some(pid) = host() else { return Duration::from_secs(1) };
        if self.pid != pid {
            *self = Tried { pid, ..Default::default() };
        }
        let doors = doors();
        if doors.is_empty() {
            if on && self.times < 3 {
                self.times += 1;
                self.leash = leash(pid);
                let first = format!("{},{}", on as u8, self.leash);
                let r = barre::library().and_then(|l| share(&l).and_then(|_| barre::attach(pid, &l, &first)));
                match r {
                    Ok(()) => self.times = 0,
                    Err(e) if self.times >= 3 => crate::journal!("notifications : {e:#}"),
                    Err(_) => {}
                }
            }
            return calm;
        }
        if self.said.as_ref().is_none_or(|(o, d)| *o != on || *d != doors) {
            if self.leash == 0 {
                self.leash = leash(pid);
            }
            for d in &doors {
                // Ce programme dort presque toujours : il l'apprendra en se réveillant.
                let _ = unsafe { PostMessageW(Some(HWND(*d as *mut _)), SET, WPARAM(on as usize), LPARAM(self.leash)) };
            }
            crate::journal!("notifications {}", if on { "en verre" } else { "de Windows" });
            self.said = Some((on, doors));
        }
        calm
    }
}

/// Garde ces panneaux habillés, même quand Windows relance le programme qui les dessine.
pub struct Keeper {
    tell: Option<Sender<()>>,
    gone: Receiver<()>,
}
impl Keeper {
    pub fn start(shared: Arc<Shared>) -> Keeper {
        let ((tell, asked), (left, gone)) = (channel::<()>(), channel());
        std::thread::spawn(move || {
            let mut t = Tried::default();
            loop {
                let on = shared.config.lock().toasts;
                match asked.recv_timeout(t.step(on)) {
                    Ok(()) => while asked.try_recv().is_ok() {},
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            if !doors().is_empty() {
                t.step(false);
            }
            let _ = left.send(());
        });
        Keeper { tell: Some(tell), gone }
    }
    pub fn refresh(&self) {
        if let Some(t) = &self.tell {
            let _ = t.send(());
        }
    }
}
impl Drop for Keeper {
    fn drop(&mut self) {
        self.tell = None;
        // Endormi, le programme de Windows ferait attendre : tant pis, il s'en apercevra tout seul.
        let _ = self.gone.recv_timeout(Duration::from_secs(2));
    }
}

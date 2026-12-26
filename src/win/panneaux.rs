//! Les notifications et le panneau de l'heure, vus de GlassDesk : charge la même bibliothèque que pour la barre dans le programme de
//! Windows qui les dessine.
use super::wide;
use anyhow::{Context, Result};
use std::path::Path;
use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::*;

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

//! Mettre le PC en veille, le redémarrer ou l'éteindre, comme le fait le menu de Windows.
use crate::menu::Power;
use anyhow::{bail, Result};
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Shutdown::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn abilities() -> SYSTEM_POWER_CAPABILITIES {
    let mut c = SYSTEM_POWER_CAPABILITIES::default();
    let _ = unsafe { GetPwrCapabilities(&mut c) };
    c
}
/// Ce PC sait-il se mettre en veille ?
pub fn can_sleep() -> bool {
    let c = abilities();
    c.SystemS1 || c.SystemS2 || c.SystemS3 || c.AoAc
}

/// Windows ne laisse arrêter le PC qu'à un programme qui en demande le droit.
unsafe fn ask_right() -> Result<()> {
    let (mut t, mut id) = (HANDLE::default(), LUID::default());
    OpenProcessToken(GetCurrentProcess(), TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY, &mut t)?;
    let r = LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut id).and_then(|_| {
        let p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }] };
        AdjustTokenPrivileges(t, false, Some(&p), 0, None, None)
    });
    let _ = CloseHandle(t);
    Ok(r?)
}

/// Le démarrage rapide de Windows est-il choisi ? C'est un réglage de la personne : il est respecté.
fn is_quick_start() -> bool {
    let (mut v, mut n) = (0u32, 4u32);
    let r = unsafe { RegGetValueW(HKEY_LOCAL_MACHINE, w!("SYSTEM\\CurrentControlSet\\Control\\Session Manager\\Power"), w!("HiberbootEnabled"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n)) };
    r.is_ok() && v == 1
}

/// Rien n'est forcé : une application qui a quelque chose à enregistrer peut encore le demander.
pub fn go(what: Power) -> Result<()> {
    // Une machine d'essai ne s'arrête pas : la demande est faite pour plus tard, puis annulée.
    let wait = if cfg!(feature = "essai") { 600 } else { 0 };
    unsafe {
        ask_right()?;
        let how = match what {
            Power::Sleep => {
                let c = abilities();
                if c.AoAc && !c.SystemS3 {
                    // Ces PC-là se mettent en veille en éteignant leur écran.
                    PostMessageW(Some(HWND_BROADCAST), WM_SYSCOMMAND, WPARAM(SC_MONITORPOWER as usize), LPARAM(2))?;
                } else if !SetSuspendState(false, false, false) {
                    bail!("la veille est refusée : {}", windows::core::Error::from_thread().message());
                }
                return Ok(());
            }
            Power::Restart => SHUTDOWN_RESTART,
            Power::Off if is_quick_start() => SHUTDOWN_POWEROFF | SHUTDOWN_HYBRID,
            Power::Off => SHUTDOWN_POWEROFF,
        };
        let r = InitiateShutdownW(None, None, wait, how, SHTDN_REASON_FLAG_PLANNED);
        if wait > 0 {
            println!("        arrêt demandé, {what:?} : {r}, puis annulé : {}", AbortSystemShutdownW(None).is_ok());
        }
        match WIN32_ERROR(r) {
            ERROR_SUCCESS | ERROR_SHUTDOWN_IS_SCHEDULED | ERROR_SHUTDOWN_IN_PROGRESS => Ok(()),
            ERROR_SHUTDOWN_USERS_LOGGED_ON => bail!("une autre personne a encore sa session ouverte sur ce PC"),
            e => bail!("{}", windows::core::Error::from(e.to_hresult()).message()),
        }
    }
}

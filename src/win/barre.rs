//! La barre des tâches, vue de GlassDesk : charge `barre.dll` dans l'explorateur, puis lui envoie les réglages.
use super::wide;
use anyhow::{bail, Context, Result};
use std::path::Path;
use windows::core::{s, w, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Les mêmes que dans `barre/src/lib.rs`.
const ID: GUID = GUID::from_u128(0x6d3f1a52_9c0e_4b7e_a1d4_5b0c7e2f8a31);
const CLASS: PCWSTR = w!("GlassDeskBarre2");
const SET: u32 = WM_APP + 1;

/// Les fenêtres par lesquelles la barre reçoit ses réglages. Vide : la bibliothèque n'est pas encore chargée.
fn doors() -> Vec<HWND> {
    let (mut v, mut last) = (vec![], None);
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, CLASS, None) } {
        if h.is_invalid() || v.contains(&h) {
            break;
        }
        v.push(h);
        last = Some(h);
    }
    v
}
pub fn is_loaded() -> bool {
    !doors().is_empty()
}

/// Le programme qui dessine la barre des tâches. `None` : il est en train de démarrer.
pub fn explorer() -> Option<u32> {
    unsafe {
        let h = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        (pid != 0).then_some(pid)
    }
}

/// Envoie un réglage : `look` 0 normale, 1 transparente, 2 verre, 3 îlot ; `veil` : voile noir. `false` : pas encore chargée.
pub fn set(look: u8, veil: u8) -> bool {
    let doors = doors();
    let pid = std::process::id() as isize;
    for h in &doors {
        unsafe {
            let _ = SendMessageTimeoutW(*h, SET, WPARAM(look as usize | (veil as usize) << 8), LPARAM(pid), SMTO_ABORTIFHUNG, 2000, None);
        }
    }
    !doors.is_empty()
}

type Attach = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> HRESULT;

/// Demande à Windows de charger la bibliothèque dans l'explorateur, avec son premier réglage.
pub fn load(library: &Path, look: u8, veil: u8) -> Result<()> {
    let pid = explorer().context("la barre des tâches n'est pas encore là")?;
    let path = wide(&library.to_string_lossy());
    let first = wide(&format!("{look},{veil},{}", std::process::id()));
    unsafe {
        let m = LoadLibraryExW(w!("Windows.UI.Xaml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let f: Attach = std::mem::transmute(GetProcAddress(m, s!("InitializeXamlDiagnosticsEx")).context("ce Windows ne propose pas cette fonction")?);
        let mut last = HRESULT(0);
        // Chaque outil branché sur l'explorateur prend un numéro : on cherche le premier libre.
        for i in 1..=60 {
            let name = wide(&format!("VisualDiagConnection{i}"));
            last = f(PCWSTR(name.as_ptr()), pid, PCWSTR::null(), PCWSTR(path.as_ptr()), ID, PCWSTR(first.as_ptr()));
            if last != HRESULT::from_win32(ERROR_NOT_FOUND.0) {
                break;
            }
        }
        if last.is_err() {
            bail!("l'explorateur a refusé : {:#010x} {}", last.0, last.message());
        }
    }
    Ok(())
}

/// La barre est-elle dessinée ? Trop tôt, l'explorateur refuserait la bibliothèque, et pour de bon.
fn is_drawn() -> bool {
    unsafe {
        let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), None) else { return false };
        IsWindowVisible(h).as_bool() && FindWindowExW(Some(h), None, w!("Windows.UI.Composition.DesktopWindowContentBridge"), None).is_ok_and(|b| !b.is_invalid())
    }
}

// ---------------- La surveillance de la barre ----------------

use crate::app::{Bar, Shared};
use crate::config::Look;
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

#[cfg(barre)]
const LIBRARY: &[u8] = include_bytes!("../../barre/barre.dll");
#[cfg(not(barre))]
const LIBRARY: &[u8] = &[];

/// Écrit la bibliothèque sur le disque, sous un nom propre à son contenu : l'explorateur garde l'ancienne ouverte.
fn library() -> Result<std::path::PathBuf> {
    use sha2::{Digest, Sha256};
    if LIBRARY.is_empty() {
        bail!("cette construction n'a pas la partie qui habille la barre");
    }
    let d = crate::config::store();
    let name = format!("barre-{}.dll", &hex::encode(Sha256::digest(LIBRARY))[..10]);
    let to = d.join(&name);
    if std::fs::read(&to).map(|b| b != LIBRARY).unwrap_or(true) {
        std::fs::create_dir_all(&d)?;
        std::fs::write(&to, LIBRARY).with_context(|| format!("impossible d'écrire {}", to.display()))?;
    }
    // Les anciennes partent dès que l'explorateur les a lâchées.
    for f in std::fs::read_dir(&d)?.flatten() {
        let n = f.file_name().to_string_lossy().to_string();
        if n.starts_with("barre-") && n != name {
            let _ = std::fs::remove_file(f.path());
        }
    }
    Ok(to)
}

/// Garde la barre habillée comme demandé, même quand l'explorateur redémarre.
pub struct Keeper {
    tell: Option<Sender<()>>,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Keeper {
    pub fn start(shared: Arc<Shared>) -> Keeper {
        let (tell, asked) = channel::<()>();
        let join = std::thread::spawn(move || {
            let mut tried: Option<(u32, Instant, u32)> = None;
            loop {
                let wait = step(&shared, &mut tried);
                match asked.recv_timeout(wait) {
                    // Plusieurs demandes d'affilée (le curseur du voile) : seule la dernière compte.
                    Ok(()) => while asked.try_recv().is_ok() {},
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            set(0, 0);
        });
        Keeper { tell: Some(tell), join: Some(join) }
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
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

fn say(shared: &Shared, b: Bar) {
    let mut now = shared.bar.lock();
    if *now != b {
        if let Bar::Failed(e) = &b {
            crate::journal!("barre des tâches : {e}");
        }
        *now = b;
        crate::ui::wake();
    }
}

/// Une vérification. `tried` : l'explorateur déjà essayé, quand, et combien de fois.
fn step(shared: &Shared, tried: &mut Option<(u32, Instant, u32)>) -> Duration {
    let (look, veil) = {
        let c = shared.config.lock();
        (match c.look {
            Look::Plain => 0,
            Look::Clear => 1,
            Look::Glass => 2,
            Look::Island => 3,
        }, c.shade())
    };
    let calm = Duration::from_secs(4);
    if set(look, veil) {
        say(shared, if look == 0 { Bar::Plain } else { Bar::Dressed });
        return calm;
    }
    if look == 0 {
        say(shared, Bar::Plain);
        return calm;
    }
    let Some(pid) = explorer() else {
        say(shared, Bar::Working);
        return Duration::from_secs(1);
    };
    let now = Instant::now();
    let (since, times) = match tried {
        Some((p, t, n)) if *p == pid => (*t, *n),
        _ => {
            *tried = Some((pid, now, 0));
            (now, 0)
        }
    };
    // Certaines versions de Windows nomment autrement cette partie de la barre : après 25 secondes, on essaie quand même.
    if !is_drawn() && now.duration_since(since) < Duration::from_secs(25) {
        say(shared, Bar::Working);
        return Duration::from_millis(700);
    }
    if times >= 3 {
        return calm;
    }
    say(shared, Bar::Working);
    if let Some(t) = tried {
        t.2 += 1;
    }
    let r = library().and_then(|l| load(&l, look, veil));
    let until = Instant::now() + Duration::from_secs(6);
    while r.is_ok() && Instant::now() < until {
        if is_loaded() {
            crate::journal!("barre des tâches habillée");
            return Duration::ZERO;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if times + 1 >= 3 {
        say(shared, Bar::Failed(match r {
            Err(e) => format!("{e:#}"),
            Ok(()) => "l'explorateur n'a pas répondu".into(),
        }));
    }
    Duration::from_secs(5)
}

/// Relance l'explorateur : le dernier recours quand la barre refuse de changer.
pub fn restart_explorer() {
    use windows::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    let Some(pid) = explorer() else { return };
    unsafe {
        if let Ok(p) = OpenProcess(PROCESS_TERMINATE, false, pid) {
            // Ce code de sortie demande à Windows de le relancer tout seul.
            let _ = TerminateProcess(p, 1);
            let _ = CloseHandle(p);
        }
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(4));
        if explorer().is_none() {
            let _ = std::process::Command::new("explorer.exe").spawn();
        }
    });
}

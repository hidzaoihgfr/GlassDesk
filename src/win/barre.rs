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
/// Une version de la bibliothèque : sa fenêtre, l'aspect le plus récent qu'elle connaît, et si elle sait céder sa place.
struct Known {
    class: PCWSTR,
    most: u8,
    leaves: bool,
}
/// La première est celle livrée ici.
const KNOWN: [Known; 11] = [
    Known { class: w!("GlassDeskBarre11"), most: 3, leaves: true },
    Known { class: w!("GlassDeskBarre10"), most: 3, leaves: true },
    Known { class: w!("GlassDeskBarre9"), most: 3, leaves: true },
    Known { class: w!("GlassDeskBarre8"), most: 3, leaves: true },
    Known { class: w!("GlassDeskBarre7"), most: 3, leaves: true },
    Known { class: w!("GlassDeskBarre6"), most: 3, leaves: true },
    Known { class: w!("GlassDeskBarre5"), most: 3, leaves: true },
    Known { class: w!("GlassDeskBarre4"), most: 3, leaves: true },
    Known { class: w!("GlassDeskBarre3"), most: 3, leaves: true },
    Known { class: w!("GlassDeskBarre2"), most: 3, leaves: true },
    Known { class: w!("GlassDeskBarre1"), most: 2, leaves: false },
];
const SET: u32 = WM_APP + 1;
const LEAVE: u32 = WM_APP + 3;
const VOLUME: u32 = WM_APP + 4;
const FRONT: u32 = WM_APP + 6;

/// Les fenêtres par lesquelles une version de la bibliothèque reçoit ses réglages. Vide : elle n'est pas chargée.
fn doors(class: PCWSTR) -> Vec<HWND> {
    let (mut v, mut last) = (vec![], None);
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, class, None) } {
        if h.is_invalid() || v.contains(&h) {
            break;
        }
        v.push(h);
        last = Some(h);
    }
    v
}
/// La bibliothèque de cette version est-elle en place ?
#[cfg(feature = "essai")]
pub fn is_loaded() -> bool {
    !doors(KNOWN[0].class).is_empty()
}

/// Là où envoyer la musique.
pub fn rooms() -> Vec<isize> {
    doors(KNOWN[0].class).into_iter().map(|h| h.0 as isize).collect()
}
/// Montre un instant le volume, de 0 à 100, à la place de l'avancée du morceau.
pub fn show_volume(v: usize) {
    for h in doors(KNOWN[0].class) {
        send(h, VOLUME, v);
    }
}

/// Demande à l'explorateur d'amener cette fenêtre devant. Il ne le fait que juste après un clic sur la pochette.
pub fn bring(h: HWND) -> bool {
    doors(KNOWN[0].class).into_iter().any(|d| send(d, FRONT, h.0 as usize))
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reach {
    Done,
    /// Une ancienne bibliothèque tient la barre, et doit être remplacée.
    Old,
    Missing,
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

fn send(h: HWND, msg: u32, w: usize) -> bool {
    let mut r = 0usize;
    #[cfg(feature = "essai")]
    let t = Instant::now();
    unsafe { SendMessageTimeoutW(h, msg, WPARAM(w), LPARAM(std::process::id() as isize), SMTO_ABORTIFHUNG, 2000, Some(&mut r)) };
    #[cfg(feature = "essai")]
    if r != 1 || t.elapsed() > Duration::from_millis(300) {
        println!("        l'explorateur répond {r} en {:.1?}", t.elapsed());
    }
    r == 1
}

/// Un réglage de la barre. `look` : 0 normale, 1 transparente, 2 verre, 3 îlot. `veil` : voile noir.
/// `options` : 1 pour les icônes qui grossissent, 2 pour le verre à droite, 4 pour la musique à gauche, 8 pour le menu Démarrer.
#[derive(Clone, Copy, Default)]
pub struct Dress {
    pub look: u8,
    pub veil: u8,
    pub options: u8,
}

/// Envoie un réglage à la barre.
pub fn set(d: Dress) -> Reach {
    let mut old = false;
    for (i, k) in KNOWN.iter().enumerate() {
        let doors = doors(k.class);
        if doors.is_empty() {
            continue;
        }
        // En attendant mieux, une ancienne version montre au moins la barre transparente.
        let known = d.look <= k.most;
        for h in doors {
            send(h, SET, if known { d.look } else { 1 } as usize | (d.veil as usize) << 8 | (d.options as usize) << 16);
        }
        if known && (i == 0 || !k.leaves) {
            return Reach::Done;
        }
        old = true;
    }
    if old { Reach::Old } else { Reach::Missing }
}

/// Rend la barre à Windows. `false` : l'explorateur, trop occupé, n'a pas répondu.
fn give_back() -> bool {
    KNOWN.iter().flat_map(|k| doors(k.class)).fold(true, |all, h| send(h, SET, 0) && all)
}

/// Demande aux anciennes versions de céder leur place. `true` : c'est fait.
pub fn clear_old() -> bool {
    KNOWN[1..].iter().flat_map(|k| doors(k.class)).fold(true, |all, h| send(h, LEAVE, 0) && all)
}

/// Essais : fait partir la bibliothèque livrée ici, comme le ferait la version d'après.
#[cfg(feature = "essai")]
pub fn give_way() -> bool {
    doors(KNOWN[0].class).into_iter().fold(true, |all, h| send(h, LEAVE, 0) && all)
}
#[cfg(feature = "essai")]
pub fn is_next_loaded() -> bool {
    !doors(w!("GlassDeskBarre12")).is_empty()
}

type Attach = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> HRESULT;

/// Demande à Windows de charger la bibliothèque dans l'explorateur, avec son premier réglage.
pub fn load(library: &Path, d: Dress) -> Result<()> {
    let pid = explorer().context("la barre des tâches n'est pas encore là")?;
    if !attach(pid, library, &format!("{},{},{},{}", d.look, d.veil, std::process::id(), d.options))? {
        bail!("refusé : l'explorateur ne répond pas");
    }
    Ok(())
}
/// La charge dans ce programme de Windows, avec ce premier réglage. `false` : il ne répond pas, trop jeune ou endormi.
pub fn attach(pid: u32, library: &Path, first: &str) -> Result<bool> {
    let (path, first) = (wide(&library.to_string_lossy()), wide(first));
    unsafe {
        let m = LoadLibraryExW(w!("Windows.UI.Xaml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)?;
        let f: Attach = std::mem::transmute(GetProcAddress(m, s!("InitializeXamlDiagnosticsEx")).context("ce Windows ne propose pas cette fonction")?);
        let nobody = HRESULT::from_win32(ERROR_NOT_FOUND.0);
        #[cfg(feature = "essai")]
        let from = Instant::now();
        let mut last = nobody;
        for i in 1..=60 {
            let name = wide(&format!("VisualDiagConnection{i}"));
            last = f(PCWSTR(name.as_ptr()), pid, PCWSTR::null(), PCWSTR(path.as_ptr()), ID, PCWSTR(first.as_ptr()));
            if last != nobody {
                #[cfg(feature = "essai")]
                println!("        branché sur {i} : {:#010x}", last.0);
                break;
            }
        }
        if last == nobody {
            #[cfg(feature = "essai")]
            println!("        {pid} ne répond pas, en {:.1?}", from.elapsed());
            return Ok(false);
        }
        if last.is_err() {
            bail!("refusé : {:#010x} {}", last.0, last.message());
        }
    }
    Ok(true)
}

/// La barre est-elle dessinée ? Trop tôt, l'explorateur refuserait la bibliothèque, et pour de bon.
pub fn is_drawn() -> bool {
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

pub fn library() -> Result<std::path::PathBuf> {
    shelve("barre", LIBRARY)
}
/// Écrit une bibliothèque sur le disque, sous un nom propre à son contenu : l'explorateur garde l'ancienne ouverte.
pub fn shelve(what: &str, library: &[u8]) -> Result<std::path::PathBuf> {
    use sha2::{Digest, Sha256};
    if library.is_empty() {
        bail!("cette construction n'a pas la partie « {what} »");
    }
    // La barre et les notifications la demandent au même moment : une seule l'écrit, l'autre attend qu'elle soit entière.
    static ONE: parking_lot::Mutex<()> = parking_lot::Mutex::new(());
    let _one = ONE.lock();
    let d = crate::config::store();
    let name = format!("{what}-{}.dll", &hex::encode(Sha256::digest(library))[..10]);
    let to = d.join(&name);
    if std::fs::read(&to).map(|b| b != library).unwrap_or(true) {
        std::fs::create_dir_all(&d)?;
        std::fs::write(&to, library).with_context(|| format!("impossible d'écrire {}", to.display()))?;
    }
    // Les anciennes partent dès que l'explorateur les a lâchées.
    for f in std::fs::read_dir(&d)?.flatten() {
        let n = f.file_name().to_string_lossy().to_string();
        if n.starts_with(&format!("{what}-")) && n != name {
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
            let mut tried = Tried::default();
            loop {
                let wait = step(&shared, &mut tried);
                match asked.recv_timeout(wait) {
                    // Plusieurs demandes d'affilée (le curseur du voile) : seule la dernière compte.
                    Ok(()) => while asked.try_recv().is_ok() {},
                    Err(RecvTimeoutError::Timeout) => {}
                    Err(RecvTimeoutError::Disconnected) => break,
                }
            }
            let _ = (0..3).any(|_| give_back());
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
        match &b {
            Bar::Dressed => crate::journal!("barre des tâches habillée"),
            Bar::Stale => crate::journal!("barre des tâches : une ancienne version la tient, elle est à relancer"),
            Bar::Failed(e) => crate::journal!("barre des tâches : {e}"),
            _ => {}
        }
        *now = b;
        crate::ui::wake();
    }
}

/// Ce qui a déjà été tenté avec cet explorateur.
#[derive(Default)]
struct Tried {
    explorer: u32,
    since: Option<Instant>,
    times: u32,
    /// La bibliothèque est entrée, et attend que Windows dessine la barre.
    inside: Option<Instant>,
}

/// Une vérification. Renvoie le temps à attendre avant la suivante.
fn step(shared: &Shared, tried: &mut Tried) -> Duration {
    let d = {
        let c = shared.config.lock();
        let look = match c.look {
            Look::Plain => 0,
            Look::Clear => 1,
            Look::Glass => 2,
            Look::Island => 3,
        };
        Dress { look, veil: c.shade(), options: c.grow as u8 | (c.side as u8) << 1 | (c.music as u8) << 2 | (c.menu as u8) << 3 }
    };
    let look = d.look;
    let calm = Duration::from_secs(4);
    let old = match set(d) {
        Reach::Done => {
            // Relancé plus tard, l'explorateur aura droit à de nouveaux essais.
            *tried = Tried::default();
            say(shared, if look == 0 { Bar::Plain } else { Bar::Dressed });
            return calm;
        }
        Reach::Old => true,
        Reach::Missing => false,
    };
    if look == 0 && d.options & 8 == 0 {
        say(shared, Bar::Plain);
        return calm;
    }
    // La toute première version ne sait pas céder sa place : il faut relancer la barre, une fois.
    if old && !clear_old() {
        say(shared, Bar::Stale);
        return calm;
    }
    let Some(pid) = explorer() else {
        say(shared, Bar::Working);
        return Duration::from_secs(1);
    };
    if tried.explorer != pid {
        *tried = Tried { explorer: pid, ..Default::default() };
    }
    // Elle habille la barre toute seule, dès que Windows la dessine. Un explorateur qui démarre peut prendre son temps.
    if let Some(t) = tried.inside {
        if t.elapsed() < Duration::from_secs(20) {
            return Duration::from_millis(150);
        }
        tried.inside = None;
        if tried.times >= 3 {
            say(shared, Bar::Failed("l'explorateur n'a pas répondu".into()));
        }
    }
    if tried.times >= 3 {
        return calm;
    }
    say(shared, Bar::Working);
    // Certaines versions de Windows nomment autrement cette partie de la barre : après 25 secondes, on essaie quand même.
    let since = *tried.since.get_or_insert_with(Instant::now);
    if !is_drawn() && since.elapsed() < Duration::from_secs(25) {
        return Duration::from_millis(700);
    }
    tried.times += 1;
    match library().and_then(|l| load(&l, d)) {
        Ok(()) => {
            tried.inside = Some(Instant::now());
            Duration::from_millis(100)
        }
        Err(e) => {
            if tried.times >= 3 {
                say(shared, Bar::Failed(format!("{e:#}")));
            }
            Duration::from_secs(5)
        }
    }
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

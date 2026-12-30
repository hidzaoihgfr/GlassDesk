//! La recherche sur les disques, côté Windows : où regarder, quand, et ce que le menu en montre.
//! Seuls les noms sont notés, dans un fichier qui reste sur ce PC. Aucun disque n'est parcouru pendant un jeu.
//!
//! Trois fils, pour qu'aucun n'attende un disque endormi à la place d'un autre : `Seek` répond au menu avec ce qu'il a en mémoire,
//! `roam` parcourt les disques, et `look` vérifie que les réponses existent encore et va chercher leurs images.
use super::menu::{change, knows};
use super::{applis, veille, wide};
use crate::app::Shared;
use crate::config;
use crate::menu::partout::{is_program, patience, shown, title, walk, whereabouts, Index, Patience, Root, Sort};
use crate::menu::recherche::plain;
use crate::menu::{is_path, reglages, App, Kind, More, Thing};
use crate::polices;
use eframe::egui::ColorImage;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};
use windows::core::{GUID, HSTRING, PCWSTR};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END, THREAD_PRIORITY_LOWEST};
use windows::Win32::UI::Shell::*;

/// Les programmes des applications que Windows connaît, en minuscules, et le nom de chacune pour lui.
pub static KNOWN: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
/// Jusqu'à quand les disques sont laissés à ce qui vient de s'ouvrir.
static REST: Mutex<Option<Instant>> = Mutex::new(None);
/// Pour prévenir que les réglages ont changé.
static DOOR: Mutex<Option<Sender<Quest>>> = Mutex::new(None);

/// Quand le menu s'ouvre, les disques sont relus si la dernière fois date de plus de deux heures.
const AGAIN: Duration = Duration::from_secs(2 * 3600);
/// Bien plus tôt quand ce qui est tapé n'existe nulle part : cela vient peut-être d'arriver.
const AGAIN_FOR_NOTHING: Duration = Duration::from_secs(2 * 60);
const AGAIN_FOR_LITTLE: Duration = Duration::from_secs(15 * 60);
/// Le temps de finir son mot.
const PAUSE: Duration = Duration::from_millis(700);
/// Quand quelqu'un attend, les disques sont lus sans se retenir, mais pas plus longtemps que ça.
const RUSH: Duration = Duration::from_secs(60);
/// Combien de réponses de chaque sorte.
const MOST: usize = 8;

/// Essais : où en est le parcours, et s'il peut recommencer sans attendre.
#[cfg(feature = "essai")]
pub mod essai {
    use std::sync::atomic::{AtomicBool, AtomicU32};
    pub static WALKING: AtomicBool = AtomicBool::new(false);
    pub static FOLDERS: AtomicU32 = AtomicU32::new(0);
    pub static AT_ONCE: AtomicBool = AtomicBool::new(false);
}

enum Quest {
    /// Ce qui est tapé.
    Find(String),
    Opened,
    Closed,
    /// Les réglages ont changé.
    Settings,
    /// Le bureau et les téléchargements, relus à chaque ouverture.
    Near(Index),
    /// Ce que le parcours a déjà trouvé, pour qui attend.
    Part(Arc<Index>),
    /// Il est fini. `None` : arrêté en route.
    Whole(Option<Arc<Index>>),
    /// L'image des réponses de cette sorte.
    Icon(String, Arc<ColorImage>),
    /// Ces réponses n'existent plus.
    Gone(HashSet<String>),
    Stop,
}

/// Ce que les fils se disent sans s'attendre.
#[derive(Default)]
struct Flags {
    over: AtomicBool,
    /// Quelqu'un attend la réponse des disques, devant le menu.
    hurry: AtomicBool,
    /// Ce parcours ne sert plus à personne.
    quit: AtomicBool,
    /// La question en cours : les images des précédentes n'intéressent plus personne.
    turn: AtomicU32,
}

/// De quoi demander. Lâché, tout s'arrête.
pub struct Seeker(Sender<Quest>);
impl Seeker {
    pub fn find(&self, t: String) {
        let _ = self.0.send(Quest::Find(t));
    }
    pub fn opened(&self) {
        let _ = self.0.send(Quest::Opened);
    }
    pub fn closed(&self) {
        let _ = self.0.send(Quest::Closed);
    }
    pub fn start(shared: Arc<Shared>) -> Seeker {
        let (tell, jobs) = channel();
        let (ask, asked) = channel();
        let (show, shows) = channel();
        let flags = Arc::new(Flags::default());
        let (f, back) = (flags.clone(), tell.clone());
        std::thread::spawn(move || roam(asked, back, f));
        let (f, back) = (flags.clone(), tell.clone());
        std::thread::spawn(move || look(shows, back, f));
        *DOOR.lock() = Some(tell.clone());
        let back = tell.clone();
        std::thread::spawn(move || {
            Seek { shared, flags: flags.clone(), ask, show, back, names: named(), on: false, far: Default::default(), part: Default::default(), close: Default::default(), read: None, looked: None, looking: false, running: false, asked: String::new(), missed: None, icons: HashMap::new() }.run(jobs);
            flags.over.store(true, Relaxed);
        });
        let _ = tell.send(Quest::Settings);
        Seeker(tell)
    }
}
impl Drop for Seeker {
    fn drop(&mut self) {
        let _ = self.0.send(Quest::Stop);
    }
}
/// À appeler quand les réglages changent : éteinte, cette recherche oublie tout aussitôt.
pub fn refresh() {
    if let Some(d) = &*DOOR.lock() {
        let _ = d.send(Quest::Settings);
    }
}

/// Un logiciel s'ouvre : il a besoin des disques plus que nous.
pub fn give_way() {
    *REST.lock() = Some(Instant::now() + Duration::from_secs(10));
}
fn is_resting() -> bool {
    REST.lock().is_some_and(|t| t > Instant::now())
}

// ---------------- Où regarder ----------------

pub fn folder(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const _));
        s.map(PathBuf::from)
    }
}
/// Un disque de ce PC, ou branché dessus. Un disque du réseau pourrait mettre une éternité à répondre.
fn is_near(root: &str) -> bool {
    const REMOVABLE: u32 = 2;
    const FIXED: u32 = 3;
    matches!(unsafe { GetDriveTypeW(PCWSTR(wide(root).as_ptr())) }, REMOVABLE | FIXED)
}
/// Ce fichier existe-t-il encore ? Sans jamais interroger le réseau.
pub fn exists(path: &str) -> bool {
    path.get(..3).is_some_and(is_near) && Path::new(path).exists()
}
fn drives() -> Vec<String> {
    let all = unsafe { GetLogicalDrives() };
    // A: et B: étaient les disquettes.
    (2..26).filter(|i| all & (1 << i) != 0).map(|i| format!("{}:\\", (b'A' + i as u8) as char)).filter(|d| is_near(d)).collect()
}

/// Les dossiers qui ont un nom à eux.
fn named() -> Vec<(PathBuf, String)> {
    let all = [
        (&FOLDERID_Desktop, "Bureau"), (&FOLDERID_PublicDesktop, "Bureau"), (&FOLDERID_Downloads, "Téléchargements"), (&FOLDERID_Documents, "Documents"), (&FOLDERID_Pictures, "Images"), (&FOLDERID_Music, "Musique"), (&FOLDERID_Videos, "Vidéos"),
        (&FOLDERID_Profile, "Vos dossiers"), (&FOLDERID_ProgramFilesX64, "Programmes"), (&FOLDERID_ProgramFilesX86, "Programmes"), (&FOLDERID_UserProgramFiles, "Vos programmes"),
    ];
    all.into_iter().filter_map(|(id, n)| Some((folder(id)?, n.to_string()))).collect()
}
/// Là où arrive ce qui est nouveau : regardé à chaque ouverture du menu. « Extraire tout » fait souvent deux dossiers l'un dans l'autre.
fn near() -> Vec<Root> {
    [&FOLDERID_Desktop, &FOLDERID_PublicDesktop, &FOLDERID_Downloads].into_iter().filter_map(folder).map(|path| Root { path, depth: 3, programs: false }).collect()
}
fn roots() -> Vec<Root> {
    let one = |id: &GUID, depth, programs| folder(id).map(|path| Root { path, depth, programs });
    let mut v: Vec<Root> = [
        one(&FOLDERID_Desktop, 9, false),
        one(&FOLDERID_PublicDesktop, 3, false),
        one(&FOLDERID_Downloads, 9, false),
        one(&FOLDERID_Documents, 10, false),
        one(&FOLDERID_Profile, 10, false),
        one(&FOLDERID_UserProgramFiles, 6, true),
        one(&FOLDERID_ProgramFilesX64, 7, true),
        one(&FOLDERID_ProgramFilesX86, 7, true),
        one(&FOLDERID_LocalAppData, 4, true),
        one(&FOLDERID_RoamingAppData, 4, true),
    ]
    .into_iter()
    .flatten()
    .collect();
    v.extend(drives().into_iter().map(|d| Root { path: d.into(), depth: 10, programs: false }));
    v
}
/// Ceux où tout se mélange : un programme posé là n'en fait pas le dossier d'un logiciel.
fn open_folders() -> HashSet<PathBuf> {
    let own = [&FOLDERID_Desktop, &FOLDERID_PublicDesktop, &FOLDERID_Downloads, &FOLDERID_Documents, &FOLDERID_Pictures, &FOLDERID_Music, &FOLDERID_Videos, &FOLDERID_Profile];
    own.into_iter().filter_map(folder).chain(drives().into_iter().map(PathBuf::from)).collect()
}
fn known() -> HashSet<String> {
    KNOWN.lock().as_ref().map(|k| k.keys().cloned().collect()).unwrap_or_default()
}

// ---------------- Parcourir les disques ----------------

fn file() -> PathBuf {
    config::store().join("noms.bin")
}
fn save(i: &Index) -> std::io::Result<()> {
    let (to, part) = (file(), file().with_extension("nouveau"));
    std::fs::create_dir_all(config::store())?;
    std::fs::write(&part, i.to_bytes())?;
    std::fs::rename(&part, &to)
}
/// Un lecteur vide ne doit pas faire surgir une fenêtre de Windows.
fn stay_calm() {
    let mut old = Default::default();
    let _ = unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&mut old)) };
}

/// Parcourt tout quand on le lui demande. Tout doucement, en passant après tous les autres programmes ; plus vite si quelqu'un
/// attend, et en donnant alors ce qui est trouvé au fur et à mesure.
fn roam(asked: Receiver<()>, back: Sender<Quest>, flags: Arc<Flags>) {
    stay_calm();
    let me = unsafe { GetCurrentThread() };
    let _ = unsafe { SetThreadPriority(me, THREAD_PRIORITY_LOWEST) };
    while asked.recv().is_ok() {
        // Les applications d'abord : leurs programmes n'ont pas à être trouvés deux fois.
        let t = Instant::now();
        while KNOWN.lock().is_none() && t.elapsed() < Duration::from_secs(40) && !flags.over.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
        #[cfg(feature = "essai")]
        essai::WALKING.store(true, Relaxed);
        let (roots, open, known) = (roots(), open_folders(), known());
        let go_on = || !flags.over.load(Relaxed) && !flags.quit.load(Relaxed);
        let (start, mut last) = (Instant::now(), Instant::now());
        let (mut told, mut gap) = (start, Duration::from_millis(500));
        let (mut quiet, mut rushed, mut folders) = (false, Duration::ZERO, 0u32);
        let (mut checked, mut game) = (None::<Instant>, false);
        let (found, whole) = walk(&roots, &open, &known, |x| {
            folders += 1;
            #[cfg(feature = "essai")]
            essai::FOLDERS.store(folders, Relaxed);
            if last.elapsed() > Duration::from_millis(40) {
                if !quiet {
                    rushed += last.elapsed();
                }
                // Un jeu ou un film en plein écran, ou un logiciel qui s'ouvre : les disques lui sont laissés.
                while go_on() && (veille::is_full() || is_resting()) {
                    std::thread::sleep(Duration::from_millis(250));
                }
                let hurry = flags.hurry.load(Relaxed);
                // Le menu est ouvert par-dessus un jeu, ou il tourne sur l'autre écran : on lui laisse la place.
                if hurry && checked.is_none_or(|t| t.elapsed() > Duration::from_millis(1500)) {
                    (checked, game) = (Some(Instant::now()), veille::is_full_somewhere());
                }
                let calm = !hurry || game || rushed > RUSH;
                if calm != quiet {
                    quiet = calm;
                    let _ = unsafe { SetThreadPriority(me, if calm { THREAD_MODE_BACKGROUND_BEGIN } else { THREAD_MODE_BACKGROUND_END }) };
                }
                // De plus en plus rarement : le recopier prend un peu de temps.
                if hurry && told.elapsed() > gap {
                    let _ = back.send(Quest::Part(Arc::new(x.clone())));
                    (told, gap) = (Instant::now(), gap * 8 / 5);
                }
                last = Instant::now();
            }
            go_on()
        });
        if quiet {
            let _ = unsafe { SetThreadPriority(me, THREAD_MODE_BACKGROUND_END) };
        }
        if whole {
            crate::journal!("disques lus en {:.0} s : {} noms", start.elapsed().as_secs_f32(), found.len());
            if let Err(e) = save(&found) {
                crate::journal!("noms des fichiers : {e}");
            }
        }
        #[cfg(feature = "essai")]
        println!("        parcours {} en {:.1?}, dont {:.1?} sans se retenir : {folders} dossiers, {} noms", if whole { "fini" } else { "arrêté" }, start.elapsed(), rushed, found.len());
        #[cfg(feature = "essai")]
        essai::WALKING.store(false, Relaxed);
        if back.send(Quest::Whole(whole.then(|| Arc::new(found)))).is_err() {
            return;
        }
    }
}

// ---------------- Vérifier, et montrer ----------------

struct Look {
    turn: u32,
    /// Chaque réponse, et le nom de l'image qui lui manque.
    all: Vec<(String, Option<String>)>,
    /// Celles qui n'existent plus, pour qui les attend encore.
    gone: Sender<HashSet<String>>,
}

/// Un disque endormi met des secondes à répondre : ce fil attend à la place des autres.
fn look(jobs: Receiver<Look>, back: Sender<Quest>, flags: Arc<Flags>) {
    stay_calm();
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    while let Ok(mut l) = jobs.recv() {
        // Seule la dernière question compte.
        while let Ok(next) = jobs.try_recv() {
            l = next;
        }
        let gone: HashSet<String> = l.all.iter().filter(|(id, _)| !exists(id)).map(|a| a.0.clone()).collect();
        let _ = l.gone.send(gone.clone());
        if !gone.is_empty() {
            let _ = back.send(Quest::Gone(gone.clone()));
        }
        // Un nom japonais, par exemple, demande une police de plus.
        let had = polices::version();
        l.all.iter().filter(|(id, _)| !gone.contains(id)).for_each(|(id, _)| polices::prepare(id.rsplit('\\').next().unwrap_or(id)));
        if polices::version() != had {
            change(|_| {});
        }
        let mut done = HashSet::new();
        for (id, key) in l.all {
            if flags.turn.load(Relaxed) != l.turn {
                break;
            }
            let Some(key) = key.filter(|k| !gone.contains(&id) && done.insert(k.clone())) else { continue };
            if let Some(i) = icon(&id) {
                let _ = back.send(Quest::Icon(key, Arc::new(i)));
            }
        }
    }
}

/// Tous les PDF ont la même image : une seule suffit. Un programme a la sienne.
fn icon_key(id: &str, kind: Kind) -> String {
    match kind {
        Kind::File => format!("*.{}", id.rsplit_once('.').map_or("", |e| e.1).to_lowercase()),
        Kind::Folder => "dossier".into(),
        _ => id.to_string(),
    }
}
/// L'image que l'explorateur montre pour ce fichier.
pub fn icon(path: &str) -> Option<ColorImage> {
    let i: IShellItem = unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None) }.ok()?;
    applis::icon_of(&i)
}

// ---------------- Répondre ----------------

struct Seek {
    shared: Arc<Shared>,
    flags: Arc<Flags>,
    ask: Sender<()>,
    show: Sender<Look>,
    back: Sender<Quest>,
    names: Vec<(PathBuf, String)>,
    on: bool,
    /// Tout ce PC, tel qu'il a été lu la dernière fois, ce que le parcours en cours a déjà trouvé, et le bureau à l'instant.
    far: Arc<Index>,
    part: Arc<Index>,
    close: Index,
    /// Quand tout ce PC a été lu en entier, et quand le bureau et les téléchargements l'ont été.
    read: Option<SystemTime>,
    looked: Option<Instant>,
    looking: bool,
    running: bool,
    /// Ce qui est tapé, et quand relire les disques si personne ne change d'avis d'ici là.
    asked: String,
    missed: Option<Instant>,
    icons: HashMap<String, Arc<ColorImage>>,
}

impl Seek {
    fn run(mut self, jobs: Receiver<Quest>) {
        let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        let mut waiting: VecDeque<Quest> = VecDeque::new();
        loop {
            let next = match (waiting.pop_front(), self.missed) {
                (Some(q), _) => q,
                (None, None) => match jobs.recv() {
                    Ok(q) => q,
                    Err(_) => return,
                },
                (None, Some(at)) => match jobs.recv_timeout(at.saturating_duration_since(Instant::now())) {
                    Ok(q) => q,
                    Err(RecvTimeoutError::Timeout) => {
                        self.missed = None;
                        self.read_again(true);
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => return,
                },
            };
            match next {
                Quest::Stop => return,
                Quest::Settings => self.check(),
                Quest::Opened => {
                    self.check();
                    if self.on {
                        self.glance();
                        // La toute première lecture n'est pas finie : elle se presse tant que le menu est ouvert.
                        if self.far.len() == 0 {
                            self.flags.hurry.store(true, Relaxed);
                        }
                        if self.is_due() {
                            self.read_again(false);
                        }
                    }
                }
                Quest::Closed => self.leave(),
                Quest::Find(typed) => {
                    waiting.extend(std::iter::from_fn(|| jobs.try_recv().ok()));
                    // Une lettre de plus est déjà tapée : cette question n'intéresse plus personne.
                    if typed.is_empty() {
                        self.asked.clear();
                        self.missed = None;
                    } else if self.on && !waiting.iter().any(|w| matches!(w, Quest::Find(_) | Quest::Closed | Quest::Stop)) {
                        self.asked = typed;
                        let found = self.answer();
                        self.missed = self.wait_for(&found).map(|_| Instant::now() + PAUSE);
                    }
                }
                Quest::Near(i) => {
                    if self.on {
                        self.close = i;
                        self.answer_again();
                    }
                }
                Quest::Part(i) => {
                    if self.on && self.running {
                        self.part = i;
                        self.answer_again();
                    }
                }
                Quest::Whole(i) => self.finish(i),
                Quest::Icon(key, i) => {
                    if self.icons.len() > 300 {
                        self.icons.clear();
                    }
                    change(|s| s.more.found.iter_mut().filter(|t| t.app.icon.is_none() && icon_key(&t.app.id, t.kind) == key).for_each(|t| t.app.icon = Some(i.clone())));
                    self.icons.insert(key, i);
                }
                Quest::Gone(ids) => change(|s| s.more.found.retain(|t| !ids.contains(&t.app.id))),
            }
        }
    }

    /// Le réglage vient-il de changer ? Allumée, elle retrouve sa liste ; éteinte, elle l'oublie.
    fn check(&mut self) {
        let on = self.shared.config.lock().find;
        if on == self.on {
            return;
        }
        self.on = on;
        (self.far, self.part, self.close, self.read, self.looked, self.missed) = Default::default();
        self.asked.clear();
        if on {
            // La liste de la dernière fois : pas besoin de tout relire à chaque démarrage de Windows.
            if let Some(i) = std::fs::read(file()).ok().and_then(|b| Index::from_bytes(&b)) {
                self.far = Arc::new(i);
                self.read = std::fs::metadata(file()).and_then(|m| m.modified()).ok();
            }
        } else {
            self.icons.clear();
            self.flags.hurry.store(false, Relaxed);
            self.flags.quit.store(true, Relaxed);
            let _ = std::fs::remove_file(file());
        }
        change(|s| (s.wide, s.more) = (on, More::default()));
        if on && self.far.len() == 0 {
            // La toute première fois.
            self.read_again(false);
        }
        self.tell();
    }

    fn is_due(&self) -> bool {
        self.older_than(AGAIN)
    }
    fn older_than(&self, d: Duration) -> bool {
        // Une date à venir : l'horloge de ce PC a changé, on ne s'y fie plus.
        self.read.is_none_or(|t| t.elapsed().map_or(true, |e| e > d))
    }

    /// Relit les disques. `wait` : quelqu'un attend la réponse.
    fn read_again(&mut self, wait: bool) {
        if wait {
            self.flags.hurry.store(true, Relaxed);
        }
        if !self.running {
            self.running = true;
            self.flags.quit.store(false, Relaxed);
            let _ = self.ask.send(());
        }
        self.tell();
    }
    /// Dit au menu si les disques cherchent encore pour lui.
    fn tell(&mut self) {
        let on = self.running && (self.far.len() == 0 || self.flags.hurry.load(Relaxed));
        if on != std::mem::replace(&mut self.looking, on) {
            change(|s| s.looking = on);
        }
    }
    fn finish(&mut self, i: Option<Arc<Index>>) {
        self.running = false;
        self.part = Default::default();
        let again = i.is_none() && self.on && (self.far.len() == 0 || self.flags.hurry.load(Relaxed));
        if !self.on {
            // Éteinte pendant le parcours : la liste qui vient d'être écrite ne doit pas rester.
            let _ = std::fs::remove_file(file());
        } else if let Some(i) = i {
            (self.far, self.read) = (i, Some(SystemTime::now()));
        }
        if again {
            // Arrêté parce que personne n'attendait, et quelqu'un attend de nouveau.
            return self.read_again(false);
        }
        self.flags.hurry.store(false, Relaxed);
        self.answer_again();
        self.tell();
    }
    /// Le menu se ferme : plus personne n'attend. La toute première lecture continue, tout doucement.
    fn leave(&mut self) {
        self.asked.clear();
        self.missed = None;
        self.flags.turn.fetch_add(1, Relaxed);
        self.flags.hurry.store(false, Relaxed);
        if self.far.len() > 0 && self.running && !self.is_due() {
            self.flags.quit.store(true, Relaxed);
        }
        self.tell();
    }
    /// Du nouveau sur le bureau ou dans les téléchargements ? Au pire un quart de seconde, et sans faire attendre personne.
    fn glance(&mut self) {
        if self.looked.is_some_and(|t| t.elapsed() < Duration::from_secs(8)) {
            return;
        }
        self.looked = Some(Instant::now());
        let back = self.back.clone();
        std::thread::spawn(move || {
            stay_calm();
            let t = Instant::now();
            let (i, _) = walk(&near(), &open_folders(), &known(), |_| t.elapsed() < Duration::from_millis(250));
            let _ = back.send(Quest::Near(i));
        });
    }

    fn answer_again(&mut self) {
        if !self.asked.is_empty() {
            self.answer();
        }
    }
    /// Répond au menu avec ce qui est en mémoire.
    fn answer(&mut self) -> Vec<(Kind, String)> {
        let turn = self.flags.turn.fetch_add(1, Relaxed) + 1;
        let mut found = self.search();
        let (tell, gone) = channel();
        let all = found.iter().map(|t| (t.app.id.clone(), t.app.icon.is_none().then(|| icon_key(&t.app.id, t.kind)))).collect();
        let _ = self.show.send(Look { turn, all, gone: tell });
        // Effacé depuis, il n'a pas à se montrer. Si le disque dort, tant pis : on le saura plus tard.
        if let Ok(gone) = gone.recv_timeout(Duration::from_millis(60)) {
            found.retain(|t| !gone.contains(&t.app.id));
        }
        let mut count = [0usize; 3];
        found.retain(|t| {
            let n = &mut count[match t.kind {
                Kind::Program => 0,
                Kind::Folder => 1,
                _ => 2,
            }];
            *n += 1;
            *n <= MOST
        });
        let ids = found.iter().map(|t| (t.kind, t.app.id.clone())).collect();
        change(|s| s.more = More { asked: self.asked.clone(), found });
        ids
    }

    /// Faut-il relire les disques pour ce qui est tapé ? Ce qu'on vient d'installer n'est pas encore dans la liste.
    fn wait_for(&self, found: &[(Kind, String)]) -> Option<()> {
        let typed = plain(&self.asked);
        let after = match patience(&typed, found.iter().map(|(k, id)| (*k == Kind::File, id.as_str()))) {
            _ if knows(&typed) || !reglages::find(&self.asked).is_empty() => return None,
            Patience::Found => return None,
            Patience::Little => AGAIN_FOR_LITTLE,
            Patience::Nothing => AGAIN_FOR_NOTHING,
        };
        #[cfg(feature = "essai")]
        if essai::AT_ONCE.load(Relaxed) {
            return Some(());
        }
        (self.running || self.older_than(after)).then_some(())
    }

    fn search(&self) -> Vec<Thing> {
        let mut seen = HashSet::new();
        let known = known();
        let thing = |id: String, name: String, kind: Kind, place: String, score: u32| Thing { app: App::new(id.clone(), name, self.icons.get(&icon_key(&id, kind)).cloned()), kind, place, score };
        let mut out: Vec<Thing> = vec![];
        // Un chemin tapé en entier, ou « %appdata% » : le voilà.
        let whole = self.asked.trim().trim_matches('"');
        let whole = if whole.starts_with('%') { applis::expand(whole) } else { whole.to_string() };
        if is_path(&whole) && whole.len() > 3 && exists(&whole) {
            let p = PathBuf::from(&whole);
            let file = p.file_name().map_or_else(|| whole.clone(), |n| n.to_string_lossy().into_owned());
            let kind = if p.is_dir() { Kind::Folder } else if is_program(&file) { Kind::Program } else { Kind::File };
            seen.insert(whole.to_lowercase());
            out.push(thing(whole.clone(), if kind == Kind::Program { title(&whole) } else { file }, kind, whereabouts(&p, &self.names), 0));
        }
        // « Téléchargements » s'appelle « Downloads » sur le disque.
        let typed = plain(&self.asked);
        for (p, name) in self.names.iter().take(7).filter(|_| typed.chars().count() >= 3) {
            let (n, id) = (plain(name), p.to_string_lossy().into_owned());
            if n.starts_with(&typed) && !out.iter().any(|t| t.app.name == *name) && seen.insert(id.to_lowercase()) {
                out.push(thing(id, name.clone(), Kind::Folder, "Vos dossiers".into(), if n == typed { 4 } else { 6 }));
            }
        }
        let mut hits: Vec<_> = [&self.close, &*self.part, &*self.far].into_iter().flat_map(|i| i.search(&self.asked, MOST + 4)).collect();
        hits.sort_by_key(|h| (h.sort, h.score));
        let mut count = [0usize; 3];
        for h in hits {
            let id = h.path.to_string_lossy().into_owned();
            let low = id.to_lowercase();
            // Déjà là, ou connu de Windows sous un autre nom.
            if count[h.sort as usize] >= MOST + 4 || known.contains(&low) || !seen.insert(low) {
                continue;
            }
            count[h.sort as usize] += 1;
            let mut place = whereabouts(&h.path, &self.names);
            // Montré sous le nom de son dossier : dire aussi le sien, il y en a peut-être plusieurs.
            let file = h.path.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default();
            if h.sort == Sort::Program && !shown(&file).starts_with(&h.name) {
                place = format!("{place} › {}", shown(&file));
            }
            out.push(thing(id, h.name, [Kind::Program, Kind::Folder, Kind::File][h.sort as usize], place, h.score));
        }
        out
    }
}

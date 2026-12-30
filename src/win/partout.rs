//! La recherche sur les disques, côté Windows : où regarder, quand, et ce que le menu en montre.
//! Seuls les noms sont notés, dans un fichier qui reste sur ce PC. Aucun disque n'est parcouru pendant un jeu.
use super::menu::change;
use super::{applis, veille, wide};
use crate::app::Shared;
use crate::config;
use crate::menu::partout::{shown, walk, whereabouts, Index, Root, Sort};
use crate::menu::{is_path, App, Kind, More, Thing};
use eframe::egui::ColorImage;
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{GUID, HSTRING, PCWSTR};
use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
use windows::Win32::System::Com::*;
use windows::Win32::System::Diagnostics::Debug::{SetThreadErrorMode, SEM_FAILCRITICALERRORS};
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN, THREAD_MODE_BACKGROUND_END};
use windows::Win32::UI::Shell::*;

/// Les programmes des applications que Windows connaît, en minuscules, et le nom de chacune pour lui.
pub static KNOWN: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);

/// Les disques sont parcourus de nouveau au plus toutes les demi-heures, quand le menu s'ouvre.
const AGAIN: Duration = Duration::from_secs(30 * 60);
/// Combien de réponses de chaque sorte.
const MOST: usize = 8;

enum Quest {
    Find(String),
    /// Le menu s'ouvre : du nouveau sur le bureau ou dans les téléchargements ?
    Opened,
    Roamed(Arc<Index>),
    Stop,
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
    pub fn start(shared: Arc<Shared>) -> Seeker {
        let (tell, jobs) = channel();
        let (ask, asked) = channel();
        let over = Arc::new(AtomicBool::new(false));
        let (o, back) = (over.clone(), tell.clone());
        std::thread::spawn(move || roam(asked, back, o));
        std::thread::spawn(move || {
            seek(shared, jobs, ask);
            over.store(true, Relaxed);
        });
        let s = Seeker(tell);
        s.opened();
        s
    }
}
impl Drop for Seeker {
    fn drop(&mut self) {
        let _ = self.0.send(Quest::Stop);
    }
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
/// Là où arrive ce qui est nouveau : regardé à chaque ouverture du menu.
fn near() -> Vec<Root> {
    [&FOLDERID_Desktop, &FOLDERID_PublicDesktop, &FOLDERID_Downloads].into_iter().filter_map(folder).map(|path| Root { path, depth: 1, programs: false }).collect()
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

/// Parcourt tout quand on le lui demande, en passant après tous les autres programmes.
fn roam(asked: Receiver<()>, back: Sender<Quest>, over: Arc<AtomicBool>) {
    let mut old = Default::default();
    unsafe {
        // Un lecteur vide ne doit pas faire surgir une fenêtre de Windows.
        let _ = SetThreadErrorMode(SEM_FAILCRITICALERRORS, Some(&mut old));
    }
    while asked.recv().is_ok() {
        while asked.try_recv().is_ok() {}
        // Les applications d'abord : leurs programmes n'ont pas à être trouvés deux fois.
        let t = Instant::now();
        while KNOWN.lock().is_none() && t.elapsed() < Duration::from_secs(40) && !over.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(200));
        }
        let (roots, open, known) = (roots(), open_folders(), known());
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN) };
        let mut n = 0u32;
        let found = walk(&roots, &open, &known, || {
            n += 1;
            // Un jeu ou un film en plein écran : les disques lui sont laissés.
            while n % 48 == 0 && veille::is_full() && !over.load(Relaxed) {
                std::thread::sleep(Duration::from_secs(2));
            }
            !over.load(Relaxed)
        });
        if let Some(Err(e)) = found.as_ref().map(save) {
            crate::journal!("noms des fichiers : {e}");
        }
        let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_END) };
        let Some(found) = found else { return };
        #[cfg(feature = "essai")]
        println!("        disques parcourus en {:.1?} : {} dossiers, {} noms", t.elapsed(), n, found.len());
        if back.send(Quest::Roamed(Arc::new(found))).is_err() {
            return;
        }
    }
}

// ---------------- Répondre ----------------

fn seek(shared: Arc<Shared>, jobs: Receiver<Quest>, ask: Sender<()>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    let names = named();
    let (mut far, mut close): (Arc<Index>, Index) = Default::default();
    let (mut looked, mut roamed): (Option<Instant>, Option<Instant>) = (None, None);
    let mut icons: HashMap<String, Arc<ColorImage>> = HashMap::new();
    let mut wide = false;
    let mut waiting: VecDeque<Quest> = VecDeque::new();
    loop {
        let Some(q) = waiting.pop_front().or_else(|| jobs.recv().ok()) else { return };
        match q {
            Quest::Stop => return,
            Quest::Roamed(i) => {
                if wide {
                    far = i;
                    change(|s| s.looking = false);
                } else {
                    // Éteinte pendant le parcours : la liste qui vient d'être écrite ne doit pas rester.
                    let _ = std::fs::remove_file(file());
                }
            }
            Quest::Opened => {
                let on = shared.config.lock().find;
                if on != wide {
                    wide = on;
                    (far, close, looked, roamed) = Default::default();
                    if on {
                        // La liste de la dernière fois, en attendant la nouvelle.
                        far = std::fs::read(file()).ok().and_then(|b| Index::from_bytes(&b)).map(Arc::new).unwrap_or_default();
                    } else {
                        icons.clear();
                        let _ = std::fs::remove_file(file());
                    }
                    let looking = on && far.len() == 0;
                    change(|s| (s.wide, s.looking, s.more) = (on, looking, More::default()));
                }
                if !on {
                    continue;
                }
                if roamed.is_none_or(|t| t.elapsed() > AGAIN) {
                    roamed = Some(Instant::now());
                    let _ = ask.send(());
                }
                if looked.is_none_or(|t| t.elapsed() > Duration::from_secs(8)) {
                    // Au pire quelques centaines de fichiers : cela ne se sent pas.
                    let mut left = 200;
                    let i = walk(&near(), &open_folders(), &known(), || {
                        left -= 1;
                        left > 0
                    });
                    (close, looked) = (i.unwrap_or_default(), Some(Instant::now()));
                }
            }
            Quest::Find(typed) => {
                waiting.extend(std::iter::from_fn(|| jobs.try_recv().ok()));
                // Une lettre de plus est déjà tapée : cette question n'intéresse plus personne.
                if !wide || waiting.iter().any(|w| matches!(w, Quest::Find(_))) {
                    continue;
                }
                let found = answer(&typed, &far, &close, &names, &icons);
                let none: Vec<(String, Kind)> = found.iter().filter(|t| t.app.icon.is_none()).map(|t| (t.app.id.clone(), t.kind)).collect();
                change(|s| s.more = More { asked: typed, found });
                for (id, kind) in none {
                    waiting.extend(std::iter::from_fn(|| jobs.try_recv().ok()));
                    if waiting.iter().any(|w| matches!(w, Quest::Find(_) | Quest::Stop)) {
                        break;
                    }
                    let key = icon_key(&id, kind);
                    let icon = match icons.get(&key) {
                        Some(i) => i.clone(),
                        None => {
                            let Some(i) = icon(&id) else { continue };
                            if icons.len() > 300 {
                                icons.clear();
                            }
                            icons.entry(key).or_insert(Arc::new(i)).clone()
                        }
                    };
                    change(|s| s.more.found.iter_mut().filter(|t| t.app.id == id).for_each(|t| t.app.icon = Some(icon.clone())));
                }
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

fn answer(typed: &str, far: &Index, close: &Index, names: &[(PathBuf, String)], icons: &HashMap<String, Arc<ColorImage>>) -> Vec<Thing> {
    let mut seen = HashSet::new();
    let known = known();
    let mut hits = close.search(typed, MOST);
    hits.extend(far.search(typed, MOST + 4));
    hits.sort_by_key(|h| (h.sort, h.score));
    let mut count = [0usize; 3];
    let mut out: Vec<Thing> = vec![];
    // Un chemin tapé en entier : le voilà.
    let whole = typed.trim().trim_matches('"');
    if is_path(whole) && whole.len() > 3 && exists(whole) {
        let p = PathBuf::from(whole);
        let file = p.file_name().map_or_else(|| whole.to_string(), |n| n.to_string_lossy().into_owned());
        let kind = if p.is_dir() { Kind::Folder } else if crate::menu::partout::is_program(&file) { Kind::Program } else { Kind::File };
        seen.insert(whole.to_lowercase());
        out.push(Thing { app: App::new(whole.into(), if kind == Kind::Program { shown(&file).into() } else { file }, icons.get(&icon_key(whole, kind)).cloned()), kind, place: whereabouts(&p, names), score: 0 });
    }
    for h in hits {
        if count[h.sort as usize] >= MOST {
            continue;
        }
        let id = h.path.to_string_lossy().into_owned();
        let low = id.to_lowercase();
        // Effacé depuis, déjà là, ou connu de Windows sous un autre nom.
        if known.contains(&low) || !seen.insert(low) || !exists(&id) {
            continue;
        }
        count[h.sort as usize] += 1;
        let kind = [Kind::Program, Kind::Folder, Kind::File][h.sort as usize];
        out.push(Thing { app: App::new(id.clone(), h.name, icons.get(&icon_key(&id, kind)).cloned()), kind, place: whereabouts(&h.path, names), score: h.score });
    }
    debug_assert!(Sort::Program as usize == 0);
    out
}

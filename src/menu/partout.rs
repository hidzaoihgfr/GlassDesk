//! Tout ce qui peut s'ouvrir sur ce PC, en dehors des applications que Windows connaît : logiciels posés dans un dossier, raccourcis,
//! dossiers et fichiers. Seuls les noms sont gardés, jamais ce que contiennent les fichiers, et rien ne quitte ce PC.
use super::recherche::{plain, rank};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Sort {
    Program,
    Folder,
    File,
}

/// Au-delà, la suite des fichiers est laissée de côté : les logiciels, eux, sont toujours tous notés.
const MOST_FILES: usize = 220_000;
const MOST_PROGRAMS: usize = 40_000;

/// Ce qui se lance.
const PROGRAMS: &[&str] = &["exe", "lnk", "url", "appref-ms", "bat", "cmd", "msi", "jar"];
/// Ce que personne n'ouvre jamais.
const PARTS: &[&str] = &[
    "dll", "sys", "tmp", "temp", "dat", "bin", "lock", "map", "pyc", "obj", "o", "a", "lib", "pdb", "cache", "etl", "mui", "nls", "manifest", "cat", "inf", "pak", "crdownload", "part", "partial", "idx", "db", "sqlite", "db-wal", "db-shm", "ldb", "rlib", "rmeta", "class", "node", "so", "ini", "tlb", "ocx", "vdf", "acf", "blob", "regtrans-ms", "blf", "sst", "bak", "old", "swp",
];
/// Dossiers sans intérêt, où qu'ils soient.
const SKIP: &[&str] = &["winsxs", "node_modules", "__pycache__", "system volume information", "windows.old", "msocache", "config.msi", "_commonredist", "commonredist", "redist", "redistributables", "directx", "temp", "tmp", "cache", "caches", "installer cache", "package cache", "shadercache", "appdata"];
/// Et ceux qui n'en ont pas à la racine d'un disque seulement : bien des jeux rangent leur programme dans un dossier « Windows ».
const SKIP_AT_ROOT: &[&str] = &["windows", "programdata", "recovery", "perflogs", "intel", "amd", "nvidia"];
fn is_skipped(name: &str, root: bool) -> bool {
    // « C:\Temp » a été créé exprès par quelqu'un, qui y range peut-être ses outils.
    if root { SKIP_AT_ROOT.contains(&name) || SKIP.contains(&name) && !["temp", "tmp"].contains(&name) } else { SKIP.contains(&name) }
}
/// Programmes qui accompagnent les autres, et qu'on ne lance pas soi-même.
fn is_chore(p: &str) -> bool {
    p.strip_prefix("unins").is_some_and(|r| r.is_empty() || r.starts_with(|c: char| c.is_ascii_digit()) || r.starts_with("tall"))
        || ["crashpad", "unitycrashhandler", "vcredist", "vc redist", "dxsetup", "dxwebsetup", "elevate", "squirrel", "notification helper", "crashreport", "cefprocess", "cefsubprocess", "ueprereqsetup", "dotnetfx", "ndp4", "oalinst", "createdump", "easyanticheat eos setup"].iter().any(|c| p.starts_with(c))
}
/// Souvent à côté du vrai programme : trouvable, mais jamais en premier.
fn is_aside(p: &str) -> bool {
    ["helper", "crash", "report", "updater", "update", "service", "agent", "broker", "worker", "host", "console", "cmd", "setup", "install", "uninstall", "register", "subprocess", "overlay", "diagnostic"].iter().any(|w| p.split(' ').any(|x| x == *w) || p.ends_with(w))
}

/// Ni l'un ni l'autre n'est ce qu'on ouvre d'habitude.
pub fn is_servant(p: &str) -> bool {
    is_chore(p) || is_aside(p)
}

/// Un endroit où regarder.
#[derive(Clone, Debug)]
pub struct Root {
    pub path: PathBuf,
    /// Jusqu'à combien de dossiers plus bas.
    pub depth: usize,
    /// Les logiciels seulement, comme dans « Program Files ».
    pub programs: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    dir: u32,
    /// Le nom, et le nom tel qu'on le cherche : où ils commencent, et leur longueur.
    name: (u32, u16),
    plain: (u32, u16),
    sort: Sort,
    /// Dernier changement, en heures depuis 1970.
    when: u32,
    /// Un programme d'à côté.
    aside: bool,
}

/// La liste de tous les noms, serrée : deux cent mille fichiers tiennent dans une quinzaine de mégaoctets.
#[derive(Default, Clone, PartialEq, Debug)]
pub struct Index {
    dirs: Vec<Box<str>>,
    names: String,
    plains: String,
    all: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Hit {
    pub path: PathBuf,
    /// Sans « .exe » ni « .lnk ».
    pub name: String,
    pub sort: Sort,
    /// Plus c'est petit, mieux ça répond.
    pub score: u32,
}

/// Le nom qu'on montre : sans la fin des programmes et des raccourcis, que personne ne dit.
pub fn shown(file: &str) -> &str {
    match file.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() && PROGRAMS.iter().any(|p| end.eq_ignore_ascii_case(p)) => stem,
        _ => file,
    }
}
pub fn is_program(file: &str) -> bool {
    file.rsplit_once('.').is_some_and(|(s, end)| !s.is_empty() && PROGRAMS.iter().any(|p| end.eq_ignore_ascii_case(p)))
}

impl Index {
    pub fn len(&self) -> usize {
        self.all.len()
    }
    #[cfg(test)]
    fn has(&self, name: &str) -> bool {
        self.all.iter().any(|e| self.name(e) == name)
    }
    fn name(&self, e: &Entry) -> &str {
        &self.names[e.name.0 as usize..e.name.0 as usize + e.name.1 as usize]
    }
    fn plain(&self, e: &Entry) -> &str {
        &self.plains[e.plain.0 as usize..e.plain.0 as usize + e.plain.1 as usize]
    }
    fn add(&mut self, dir: u32, file: &str, sort: Sort, when: u32, aside: bool) {
        let p = plain(if sort == Sort::Program { shown(file) } else { file });
        if p.is_empty() || file.len() > 600 {
            return;
        }
        let e = Entry { dir, name: (self.names.len() as u32, file.len() as u16), plain: (self.plains.len() as u32, p.len() as u16), sort, when, aside };
        self.names.push_str(file);
        self.plains.push_str(&p);
        self.all.push(e);
    }

    /// Ce qui répond à ce qui est tapé, les meilleurs d'abord : au plus `most` de chaque sorte.
    pub fn search(&self, typed: &str, most: usize) -> Vec<Hit> {
        let typed = plain(typed);
        let words: Vec<&str> = typed.split(' ').filter(|w| !w.is_empty()).collect();
        let Some(first) = words.first().copied() else { return vec![] };
        // Une seule lettre donnerait tout le disque.
        if typed.chars().count() < 2 {
            return vec![];
        }
        // Le nom du dossier compte aussi : « Rocket Arena\\start.exe » se trouve avec « rocket ».
        let folders: Vec<String> = self.dirs.iter().map(|d| if words.iter().any(|w| contains_loosely(d, w)) { plain(d.rsplit(['\\', '/']).next().unwrap_or(d)) } else { String::new() }).collect();
        let mut best: [Vec<(u32, u32, u16, u32, usize)>; 3] = Default::default();
        for (i, e) in self.all.iter().enumerate() {
            let p = self.plain(e);
            let folder = &folders[e.dir as usize];
            if !p.contains(first) && folder.is_empty() && !(e.sort == Sort::Program && typed.len() > 3) {
                continue;
            }
            let Some(r) = answer(p, folder, &typed, &words, e.sort) else { continue };
            // Un logiciel du même nom que son dossier est sans doute le bon.
            let same = e.sort == Sort::Program && !folder.is_empty() && (folder.starts_with(p) || p.starts_with(folder.as_str()));
            let score = r * 2 + if e.sort == Sort::Program { 0 } else { 4 } + if e.aside { 5 } else { 0 } - u32::from(same && r > 0);
            let deep = self.dirs[e.dir as usize].matches(['\\', '/']).count() as u32;
            best[e.sort as usize].push((score, if e.sort == Sort::Program { deep } else { 0 }, e.plain.1, u32::MAX - e.when, i));
        }
        let mut out = vec![];
        for mut v in best {
            v.sort_unstable();
            v.truncate(most);
            out.extend(v.into_iter().map(|(score, _, _, _, i)| {
                let e = &self.all[i];
                let file = self.name(e);
                Hit { path: Path::new(&*self.dirs[e.dir as usize]).join(file), name: if e.sort == Sort::Program { shown(file) } else { file }.to_string(), sort: e.sort, score }
            }));
        }
        out
    }

    /// Pour la retrouver au prochain démarrage de Windows.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut o = MARK.to_vec();
        let mut put = |b: &[u8]| {
            o.extend((b.len() as u32).to_le_bytes());
            o.extend(b);
        };
        put(self.dirs.join("\n").as_bytes());
        put(self.names.as_bytes());
        put(self.plains.as_bytes());
        o.reserve(self.all.len() * 21);
        for e in &self.all {
            o.extend(e.dir.to_le_bytes());
            o.extend(e.name.0.to_le_bytes());
            o.extend(e.name.1.to_le_bytes());
            o.extend(e.plain.0.to_le_bytes());
            o.extend(e.plain.1.to_le_bytes());
            o.extend(e.when.to_le_bytes());
            o.push(e.sort as u8 | u8::from(e.aside) << 4);
        }
        o
    }
    /// `None` : le fichier est abîmé, ou vient d'une autre version.
    pub fn from_bytes(b: &[u8]) -> Option<Index> {
        let mut b = b.strip_prefix(MARK)?;
        let mut text = || {
            let n = u32::from_le_bytes(b.get(..4)?.try_into().ok()?) as usize;
            let t = std::str::from_utf8(b.get(4..4 + n)?).ok()?.to_string();
            b = &b[4 + n..];
            Some(t)
        };
        let (dirs, names, plains) = (text()?, text()?, text()?);
        let dirs: Vec<Box<str>> = dirs.split('\n').map(Into::into).collect();
        if b.len() % 21 != 0 {
            return None;
        }
        let mut all = Vec::with_capacity(b.len() / 21);
        for c in b.chunks_exact(21) {
            let four = |i: usize| u32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]);
            let two = |i: usize| u16::from_le_bytes([c[i], c[i + 1]]);
            let e = Entry { dir: four(0), name: (four(4), two(8)), plain: (four(10), two(14)), when: four(16), sort: [Sort::Program, Sort::Folder, Sort::File].get((c[20] & 15) as usize).copied()?, aside: c[20] >> 4 != 0 };
            let whole = |t: &str, (at, n): (u32, u16)| t.get(at as usize..at as usize + n as usize).is_some();
            if e.dir as usize >= dirs.len() || !whole(&names, e.name) || !whole(&plains, e.plain) {
                return None;
            }
            all.push(e);
        }
        Some(Index { dirs, names, plains, all })
    }
}
const MARK: &[u8] = b"GlassDesk noms 1\n";

/// Le dernier dossier de ce chemin contient-il peut-être ce mot ? Sans fabriquer de texte : il y en a des dizaines de milliers.
fn contains_loosely(dir: &str, word: &str) -> bool {
    let last = dir.rsplit(['\\', '/']).next().unwrap_or(dir);
    // Un accent change la longueur : on y regarde alors de plus près.
    if !last.is_ascii() {
        return plain(last).contains(word);
    }
    let (l, w) = (last.as_bytes(), word.as_bytes());
    l.len() >= w.len() && l.windows(w.len()).any(|x| x.eq_ignore_ascii_case(w))
}

/// À quel point ce nom répond. `folder` : le nom de son dossier, vide s'il ne contient aucun des mots.
fn answer(p: &str, folder: &str, typed: &str, words: &[&str], sort: Sort) -> Option<u32> {
    let starts = |t: &str, w: &str| t.starts_with(w) || t.match_indices(w).any(|(i, _)| i > 0 && t.as_bytes()[i - 1] == b' ');
    if p == typed {
        return Some(0);
    }
    if p.starts_with(typed) {
        // « facture.pdf » pour « facture » : il ne manque que la fin.
        return Some(if sort == Sort::File && p[typed.len()..].matches(' ').count() <= 1 && p.as_bytes().get(typed.len()) == Some(&b' ') { 0 } else { 1 });
    }
    if words.iter().all(|w| p.contains(w)) {
        return Some(if starts(p, typed) { 2 } else if words.iter().all(|w| starts(p, w)) { 3 } else { 4 });
    }
    // Des mots collés, des initiales, une lettre oubliée : pour les logiciels seulement.
    if sort == Sort::Program {
        if let Some(r) = rank(p, typed) {
            return Some(r.max(3) + 1);
        }
        if !folder.is_empty() && words.iter().all(|w| starts(folder, w) || p.contains(w)) {
            return Some(5);
        }
    } else if words.len() > 1 && !folder.is_empty() && words.iter().any(|w| p.contains(w)) && words.iter().all(|w| p.contains(w) || starts(folder, w)) {
        return Some(5);
    }
    None
}

/// Parcourt ces endroits, dossier après dossier, les moins profonds d'abord.
/// `open` : dossiers où tout se mélange, comme les téléchargements. `known` : les programmes des applications connues de Windows, en
/// minuscules. `go` est appelé après chaque dossier : il peut faire patienter, et `false` arrête tout.
pub fn walk(roots: &[Root], open: &HashSet<PathBuf>, known: &HashSet<String>, mut go: impl FnMut() -> bool) -> Option<Index> {
    let mut x = Index::default();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    // Les dossiers des applications connues : leurs autres programmes passent après.
    let homes: HashSet<String> = known.iter().filter_map(|k| k.rfind(['\\', '/']).map(|i| k[..i].to_string())).filter(|h| h.matches(['\\', '/']).count() >= 2).collect();
    let mut todo: VecDeque<(PathBuf, usize, bool, bool)> = roots.iter().map(|r| (r.path.clone(), r.depth, r.programs, false)).collect();
    let (mut files, mut programs) = (0, 0);
    while let Some((dir, depth, only, theirs)) = todo.pop_front() {
        if !seen.insert(dir.clone()) {
            continue;
        }
        if !go() {
            return None;
        }
        let Ok(list) = std::fs::read_dir(&dir) else { continue };
        let list: Vec<_> = list.flatten().filter_map(|e| Some((e.file_name().into_string().ok()?, e.file_type().ok()?, e))).collect();
        let ends = |n: &str, end: &str| n.len() > end.len() && n.is_char_boundary(n.len() - end.len()) && n[n.len() - end.len()..].eq_ignore_ascii_case(end);
        // Le dossier d'un logiciel : ses images et ses textes n'intéressent personne.
        let only = only || !open.contains(&dir) && list.iter().any(|(n, _, _)| ends(n, ".dll")) && list.iter().any(|(n, _, _)| ends(n, ".exe") || ends(n, ".dll"));
        let Some(text) = dir.to_str() else { continue };
        let theirs = theirs || homes.contains(&text.to_lowercase());
        let at = x.dirs.len() as u32;
        let before = x.all.len();
        x.dirs.push(text.into());
        for (name, kind, e) in list {
            // Un raccourci vers un autre dossier ferait tourner en rond.
            if kind.is_symlink() || name.starts_with(['.', '$', '~']) {
                continue;
            }
            let Ok(about) = e.metadata() else { continue };
            if is_hidden(&about) {
                continue;
            }
            let when = about.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| (d.as_secs() / 3600) as u32);
            if kind.is_dir() {
                let low = name.to_lowercase();
                if is_skipped(&low, dir.parent().is_none()) {
                    continue;
                }
                if !only && files < MOST_FILES {
                    x.add(at, &name, Sort::Folder, when, false);
                    files += 1;
                }
                if depth > 0 {
                    // Une bibliothèque de jeux : des milliers de fichiers, et quelques programmes.
                    let games = ["steamapps", "epic games", "xboxgames", "riot games", "gog games", "origin games", "ea games", "ubisoft game launcher"].contains(&low.as_str());
                    todo.push_back((dir.join(&name), depth - 1, only || games, theirs));
                }
                continue;
            }
            if is_program(&name) {
                let p = plain(shown(&name));
                if programs < MOST_PROGRAMS && !is_chore(&p) && !known.contains(&dir.join(&name).to_string_lossy().to_lowercase()) {
                    // Dans les téléchargements, « Setup » est peut-être justement ce qu'on cherche.
                    x.add(at, &name, Sort::Program, when, theirs || only && is_aside(&p));
                    programs += 1;
                }
            } else if !only && files < MOST_FILES && !name.rsplit_once('.').is_some_and(|(_, end)| PARTS.iter().any(|p| end.eq_ignore_ascii_case(p))) {
                x.add(at, &name, Sort::File, when, false);
                files += 1;
            }
        }
        // Un dossier où rien n'a été noté n'a pas à rester.
        if x.all.len() == before {
            x.dirs.pop();
        }
    }
    x.names.shrink_to_fit();
    x.plains.shrink_to_fit();
    x.all.shrink_to_fit();
    Some(x)
}

#[cfg(windows)]
fn is_hidden(m: &std::fs::Metadata) -> bool {
    use std::os::windows::fs::MetadataExt;
    // Caché, ou réservé au système.
    m.file_attributes() & 0x6 != 0
}
#[cfg(not(windows))]
fn is_hidden(_: &std::fs::Metadata) -> bool {
    false
}

/// Où se trouve ce fichier, dit simplement : « Téléchargements › Outils ». `known` : les dossiers qui ont un nom à eux.
pub fn whereabouts(path: &Path, known: &[(PathBuf, String)]) -> String {
    let Some(dir) = path.parent() else { return String::new() };
    let near = known.iter().filter_map(|(k, n)| dir.strip_prefix(k).ok().map(|rest| (k.components().count(), n.as_str(), rest))).max_by_key(|k| k.0);
    let (first, rest) = match &near {
        Some((_, n, rest)) => (n.to_string(), rest.to_path_buf()),
        None => {
            let t = dir.to_string_lossy();
            let (disk, rest) = t.split_once(['\\', '/']).unwrap_or((&t, ""));
            (disk.to_string(), PathBuf::from(rest))
        }
    };
    let rest = rest.to_string_lossy();
    let parts: Vec<&str> = std::iter::once(first.as_str()).chain(rest.split(['\\', '/'])).filter(|p| !p.is_empty()).collect();
    // Trop profond : le début et la fin suffisent.
    if parts.len() > 4 { format!("{} › … › {}", parts[0], parts[parts.len() - 2..].join(" › ")) } else { parts.join(" › ") }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Disk(PathBuf);
    impl Disk {
        fn new(files: &[&str]) -> Disk {
            let d = std::env::temp_dir().join(format!("glassdesk-disque-{}-{:?}", std::process::id(), std::thread::current().id()));
            let _ = std::fs::remove_dir_all(&d);
            for f in files {
                let p = d.join(f);
                std::fs::create_dir_all(p.parent().unwrap()).unwrap();
                std::fs::write(p, "x").unwrap();
            }
            Disk(d)
        }
        fn index(&self) -> Index {
            let root = |p: &str, programs| Root { path: self.0.join(p), depth: 9, programs };
            let known = [self.0.join("Program Files/Blender/blender.exe").to_string_lossy().to_lowercase()].into();
            walk(&[root("moi", false), root("Program Files", true), root("D", false)], &[self.0.join("moi/Downloads")].into(), &known, || true).unwrap()
        }
    }
    impl Drop for Disk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    const FILES: &[&str] = &[
        "moi/Desktop/Rufus.lnk", "moi/Downloads/rufus-4.6p.exe", "moi/Downloads/Setup.exe", "moi/Downloads/machin.dll", "moi/Downloads/facture EDF.pdf", "moi/Documents/Papiers/Facture mars.pdf", "moi/Documents/Papiers/État des lieux.docx", "moi/Documents/node_modules/truc/index.js", "moi/AppData/Local/x.exe", "moi/.cache/y.txt",
        "D/Outils/HWiNFO/HWiNFO64.exe", "D/Outils/HWiNFO/lisezmoi.txt", "D/Outils/HWiNFO/aide.dll", "D/Jeux/Rocket Arena/start.exe", "D/Jeux/Rocket Arena/UnityCrashHandler64.exe", "D/Jeux/Rocket Arena/unins000.exe", "D/Jeux/Rocket Arena/moteur.dll", "D/Jeux/Rocket Arena/data/fond.png", "D/steamapps/common/Hades/Hades.exe", "D/steamapps/common/Hades/notice.pdf",
        "Program Files/Blender/blender.exe", "Program Files/Blender/blender-launcher.exe", "Program Files/Blender/licence.txt",
    ];

    #[test]
    fn finds_software_windows_does_not_know() {
        let d = Disk::new(FILES);
        let x = d.index();
        let first = |t: &str| x.search(t, 6).into_iter().next().map(|h| (h.name, h.sort));
        assert_eq!(first("hwinfo"), Some(("HWiNFO64".into(), Sort::Program)));
        assert_eq!(first("hw info"), Some(("HWiNFO64".into(), Sort::Program)));
        // Le nom du programme ne dit rien, celui du dossier si.
        assert_eq!(first("rocket"), Some(("start".into(), Sort::Program)));
        assert_eq!(first("hades"), Some(("Hades".into(), Sort::Program)));
        assert_eq!(first("setup"), Some(("Setup".into(), Sort::Program)));
        assert_eq!(x.search("rufus", 6).iter().filter(|h| h.sort == Sort::Program).count(), 2);
        // Une lettre oubliée.
        assert_eq!(first("hwinf64"), Some(("HWiNFO64".into(), Sort::Program)));
    }

    #[test]
    fn leaves_out_what_nobody_opens() {
        let d = Disk::new(FILES);
        let x = d.index();
        for f in ["unins000.exe", "UnityCrashHandler64.exe", "machin.dll", "index.js", "x.exe", "y.txt", "lisezmoi.txt", "fond.png", "notice.pdf", "licence.txt", "blender.exe"] {
            assert!(!x.has(f), "{f}");
        }
        assert!(x.has("facture EDF.pdf") && x.has("blender-launcher.exe") && x.has("Papiers"));
    }

    #[test]
    fn finds_files_and_folders() {
        let d = Disk::new(FILES);
        let x = d.index();
        let names = |t: &str| x.search(t, 6).into_iter().map(|h| h.name).collect::<Vec<_>>();
        assert_eq!(names("facture"), ["facture EDF.pdf", "Facture mars.pdf"]);
        assert_eq!(names("facture mars"), ["Facture mars.pdf"]);
        // Avec le nom de son dossier, sans accent.
        assert_eq!(names("papiers etat"), ["État des lieux.docx"]);
        assert_eq!(names("papiers"), ["Papiers"]);
        assert!(names("f").is_empty() && names("zzz").is_empty());
        assert_eq!(x.search("papiers", 6)[0].path, d.0.join("moi/Documents/Papiers"));
    }

    #[test]
    fn skips_windows_but_not_the_games() {
        assert!(is_skipped("windows", true) && is_skipped("nvidia", true) && is_skipped("temp", false) && is_skipped("node_modules", true));
        assert!(!is_skipped("windows", false) && !is_skipped("nvidia", false) && !is_skipped("temp", true));
        let d = Disk::new(&["D/Jeux/Fable/Windows/Fable.exe"]);
        assert!(d.index().has("Fable.exe"));
    }

    #[test]
    fn stops_when_asked() {
        let d = Disk::new(FILES);
        let mut left = 3;
        let r = walk(&[Root { path: d.0.clone(), depth: 9, programs: false }], &HashSet::new(), &HashSet::new(), || {
            left -= 1;
            left > 0
        });
        assert!(r.is_none());
    }

    #[test]
    fn comes_back_from_the_disk() {
        let d = Disk::new(FILES);
        let x = d.index();
        let b = x.to_bytes();
        assert_eq!(Index::from_bytes(&b).unwrap(), x);
        // Abîmé, il est refusé au lieu de faire tomber le menu.
        for cut in [0, 5, 20, b.len() / 2, b.len() - 1] {
            assert!(Index::from_bytes(&b[..cut]).is_none(), "{cut}");
        }
        let mut bad = b.clone();
        let n = bad.len();
        bad[n - 21..n - 17].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(Index::from_bytes(&bad).is_none());
    }

    #[test]
    fn says_where_things_are() {
        let known = [("/u/moi", "Vos dossiers"), ("/u/moi/Downloads", "Téléchargements")].map(|(p, n)| (PathBuf::from(p), n.to_string()));
        let say = |p: &str| whereabouts(Path::new(p), &known);
        assert_eq!(say("/u/moi/Downloads/a.exe"), "Téléchargements");
        assert_eq!(say("/u/moi/Downloads/Outils/a.exe"), "Téléchargements › Outils");
        assert_eq!(say("/u/moi/Projets/a.txt"), "Vos dossiers › Projets");
        assert_eq!(say("D:/Un/Deux/Trois/Quatre/a.exe"), "D: › … › Trois › Quatre");
    }

    /// Un gros disque ne ralentit pas la frappe.
    #[test]
    fn stays_quick() {
        let mut x = Index::default();
        for d in 0..4000 {
            x.dirs.push(format!("D:\\Dossier {d}\\Projet {}", d % 97).into());
            for f in 0..50 {
                x.add(d, &format!("Rapport {f} du projet {} final.docx", d % 97), Sort::File, f, false);
            }
            x.add(d, &format!("outil{d}.exe"), Sort::Program, 0, false);
        }
        let t = std::time::Instant::now();
        let n = 5;
        for q in ["rapport 12 projet", "outil39", "final", "zz", "projet 14"].iter().take(n) {
            x.search(q, 8);
        }
        let each = t.elapsed() / n as u32;
        println!("{} noms, {each:?} par recherche, {} Ko sur le disque", x.len(), x.to_bytes().len() / 1024);
        assert!(each < std::time::Duration::from_millis(if cfg!(debug_assertions) { 900 } else { 60 }), "{each:?}");
    }
}

//! Tout ce qui peut s'ouvrir sur ce PC, en dehors des applications que Windows connaît : logiciels posés dans un dossier, raccourcis,
//! dossiers et fichiers. Seuls les noms sont gardés, jamais ce que contiennent les fichiers, et rien ne quitte ce PC.
use super::recherche::{plain, rank};
use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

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
/// Des morceaux de programme : on les cherche rarement, et il y en a partout.
const CODE: &[&str] = &["h", "hpp", "hxx", "c", "cc", "cpp", "cs", "rs", "go", "java", "kt", "js", "mjs", "cjs", "ts", "jsx", "tsx", "py", "pyi", "lua", "rb", "php", "css", "scss", "json", "xml", "yml", "yaml", "toml", "cfg", "conf", "cmake", "make", "proto", "sql", "sh", "ps1", "log", "tcl", "po", "pot", "glsl", "hlsl"];
/// Ce que quelqu'un range avec ses affaires, et pas un logiciel avec les siennes.
const PAPERS: &[&str] = &["pdf", "doc", "docx", "odt", "xls", "xlsx", "ods", "ppt", "pptx", "odp", "jpg", "jpeg", "heic", "mp3", "mp4", "mov", "zip", "rar", "7z"];
/// Des dossiers qui portent ce nom chez tout le monde : ils ne disent rien des logiciels qu'ils contiennent.
const USUAL: &[&str] = &[
    "program files", "program files x86", "programs", "programmes", "users", "utilisateurs", "downloads", "telechargements", "desktop", "bureau", "documents", "jeux", "games", "steamapps", "common", "steamlibrary", "steam", "epic games", "bin", "bin32", "bin64", "binaries", "win64", "win32", "windows", "x64", "x86", "app", "apps", "applications", "logiciels", "outils", "tools", "local", "roaming", "appdata", "build", "release", "dist", "current", "resources",
];
/// Des programmes qui portent ce nom chez tout le monde : celui de leur dossier en dit plus.
const VAGUE: &[&str] = &["start", "launcher", "launch", "launchpad", "game", "app", "main", "run", "play", "player", "client", "program", "index", "default", "release", "lanceur", "jeu", "jouer", "lancer", "demarrer"];
/// Des bibliothèques de jeux : des milliers de fichiers, et quelques programmes.
const GAMES: &[&str] = &["steamapps", "epic games", "xboxgames", "riot games", "gog games", "origin games", "ea games", "ubisoft game launcher"];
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

/// Ce que les disques ont trouvé suffit-il, ou faut-il les relire ? Ce qu'on vient d'installer n'est pas encore dans la liste.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Patience {
    Found,
    /// Des fichiers seulement, et pas le logiciel du même nom.
    Little,
    Nothing,
}
/// `typed` : ce qui est tapé, sans accent. `found` : pour chaque réponse, si ce n'est qu'un fichier, et son chemin.
pub fn patience<'a>(typed: &str, found: impl Iterator<Item = (bool, &'a str)>) -> Patience {
    let words: Vec<&str> = typed.split(' ').filter(|w| !w.is_empty()).collect();
    // Trop court pour savoir, ou une vraie phrase : ce n'est pas le nom d'un logiciel.
    if typed.chars().count() < 3 || words.len() > 3 {
        return Patience::Found;
    }
    // Une réponse à une lettre près ne compte pas : c'est peut-être un autre logiciel.
    let mut best = Patience::Nothing;
    for (file, path) in found {
        let p = plain(path);
        if words.iter().all(|w| p.contains(w)) {
            if !file {
                return Patience::Found;
            }
            best = Patience::Little;
        }
    }
    best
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
    /// Un programme d'à côté, un morceau de programme, ou le dossier d'un logiciel : trouvé, mais après les autres.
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
    /// Celui qu'on montre : sans « .exe » ni « .lnk ».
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
/// Le nom qu'on montre pour un logiciel, à partir de son chemin : « start » ne dit rien à personne, le nom de son dossier, si.
pub fn title(path: &str) -> String {
    let (dir, file) = path.rsplit_once(['\\', '/']).unwrap_or(("", path));
    let name = shown(file);
    // « GX-Win64-Shipping » : la fabrique de bien des jeux ajoute cette fin.
    let short = ["-Win64-Shipping", "-Win32-Shipping", "-WinGDK-Shipping"].iter().find_map(|e| name.strip_suffix(e)).filter(|s| !s.is_empty()).unwrap_or(name);
    if is_program(file) && VAGUE.contains(&plain(short).as_str()) {
        if let Some(d) = telling(dir).last() {
            return d.to_string();
        }
    }
    short.to_string()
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
        // Le nom des dossiers compte aussi : « Rocket Arena\\Binaries\\start.exe » se trouve avec « rocket ».
        // Pour un fichier, seulement celui où il est rangé : tout ce que contient « Documents » n'est pas une réponse à « documents ».
        let folders: Vec<(String, String)> = self
            .dirs
            .iter()
            .map(|d| {
                if !words.iter().any(|w| contains_loosely(d, w)) {
                    return Default::default();
                }
                let keep = |t: String| if words.iter().any(|w| t.contains(w)) { t } else { String::new() };
                (keep(plain(last(d))), keep(around(d)))
            })
            .collect();
        let mut best: [Vec<(u32, u32, u16, u32, usize)>; 3] = Default::default();
        for (i, e) in self.all.iter().enumerate() {
            let p = self.plain(e);
            let (own, wide) = &folders[e.dir as usize];
            let folder = if e.sort == Sort::Program { wide } else { own };
            if !p.contains(first) && folder.is_empty() && !(e.sort == Sort::Program && typed.len() > 3) {
                continue;
            }
            let Some(r) = answer(p, folder, &typed, &words, e.sort) else { continue };
            // Un logiciel du même nom que son dossier est sans doute le bon.
            let same = e.sort == Sort::Program && !own.is_empty() && (own.starts_with(p) || p.starts_with(own.as_str()));
            let aside = match e.sort {
                _ if !e.aside => 0,
                Sort::Program => 5,
                // Le dossier d'un logiciel passe après le logiciel : c'est lui qu'on veut ouvrir.
                Sort::Folder => 7,
                Sort::File => 3,
            };
            let score = r * 2 + if e.sort == Sort::Program { 0 } else { 4 } + aside - u32::from(same && r > 0);
            let deep = self.dirs[e.dir as usize].matches(['\\', '/']).count() as u32;
            best[e.sort as usize].push((score, if e.sort == Sort::Program { deep } else { 0 }, e.plain.1, u32::MAX - e.when, i));
        }
        let mut out = vec![];
        for mut v in best {
            v.sort_unstable();
            // Dix fois « lisezmoi.txt » n'aide personne.
            let mut names: std::collections::HashMap<&str, usize> = Default::default();
            v = v.into_iter().filter(|t| {
                let n = names.entry(self.plain(&self.all[t.4])).or_default();
                *n += 1;
                *n <= 3
            }).take(most).collect();
            out.extend(v.into_iter().map(|(score, _, _, _, i)| {
                let e = &self.all[i];
                let file = self.name(e);
                Hit { path: Path::new(&*self.dirs[e.dir as usize]).join(file), name: if e.sort == Sort::Program { title(&format!("{}\\{file}", self.dirs[e.dir as usize])) } else { file.to_string() }, sort: e.sort, score }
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

/// Ce chemin contient-il ce mot ? Sans fabriquer de texte : il y en a des dizaines de milliers.
fn contains_loosely(dir: &str, word: &str) -> bool {
    // Un accent change la longueur : on y regarde alors de plus près.
    if !dir.is_ascii() {
        return plain(dir).contains(word);
    }
    let (l, w) = (dir.as_bytes(), word.as_bytes());
    let Some(first) = w.first().map(u8::to_ascii_lowercase) else { return true };
    l.len() >= w.len() && (0..=l.len() - w.len()).any(|i| l[i].to_ascii_lowercase() == first && l[i..i + w.len()].eq_ignore_ascii_case(w))
}
/// Le dossier lui-même, sans ceux qui le contiennent.
fn last(dir: &str) -> &str {
    dir.rsplit(['\\', '/']).next().unwrap_or(dir)
}
/// Ce que disent d'un logiciel les dossiers où il est rangé : « D:\\Jeux\\Rocket Arena\\Binaries\\Win64 » dit « rocket arena ».
fn around(dir: &str) -> String {
    telling(dir).into_iter().map(plain).collect::<Vec<_>>().join(" ")
}
/// Parmi les quatre derniers dossiers de ce chemin, ceux dont le nom dit quelque chose.
fn telling(dir: &str) -> Vec<&str> {
    let mut all: Vec<&str> = dir.split(['\\', '/']).filter(|p| !p.is_empty() && !p.ends_with(':')).collect();
    // « C:\\Users\\Camille » : le nom de la personne ne dit rien non plus.
    if all.first().is_some_and(|f| f.eq_ignore_ascii_case("users")) {
        all.drain(..all.len().min(2));
    }
    all.drain(..all.len().saturating_sub(4));
    all.retain(|p| {
        let p = plain(p);
        !p.is_empty() && !USUAL.contains(&p.as_str())
    });
    all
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

/// Un disque en ligne, comme celui de Google Drive, se fait passer pour un vrai et met une éternité à répondre : les dossiers les moins
/// profonds, lus en premier, suffiront. Combien de dossiers lus, et en combien de temps.
fn is_too_slow((folders, spent): (u32, Duration)) -> bool {
    spent > Duration::from_secs(90) && spent > Duration::from_millis(50) * folders
}

/// Parcourt ces endroits, dossier après dossier, les moins profonds d'abord, et parmi eux les derniers changés.
/// `open` : dossiers où tout se mélange, comme les téléchargements. `known` : les programmes des applications connues de Windows, en
/// minuscules. `go` est appelé avant chaque dossier, avec ce qui est déjà trouvé : il peut faire patienter, et `false` arrête tout.
/// Rend ce qui a été trouvé, et si tout a été vu. Un disque trop lent n'est lu qu'en partie, et compte comme vu.
pub fn walk(roots: &[Root], open: &HashSet<PathBuf>, known: &HashSet<String>, mut go: impl FnMut(&Index) -> bool) -> (Index, bool) {
    struct Step {
        dir: PathBuf,
        depth: usize,
        /// Les programmes seulement.
        only: bool,
        /// Chez une application que Windows connaît déjà.
        theirs: bool,
        /// Où ce dossier est noté.
        entry: Option<usize>,
        /// De quel endroit il vient.
        root: usize,
    }
    let mut x = Index::default();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    // Les dossiers des applications connues : leurs autres programmes passent après.
    let mixed: HashSet<String> = open.iter().map(|o| o.to_string_lossy().trim_end_matches(['\\', '/']).to_lowercase()).collect();
    let homes: HashSet<String> = known.iter().filter_map(|k| k.rfind(['\\', '/']).map(|i| k[..i].to_string())).filter(|h| h.matches(['\\', '/']).count() >= 2 && !mixed.contains(h)).collect();
    let mut todo: VecDeque<Step> = roots.iter().enumerate().map(|(i, r)| Step { dir: r.path.clone(), depth: r.depth, only: r.programs, theirs: false, entry: None, root: i }).collect();
    let mut costs = vec![(0u32, Duration::ZERO); roots.len()];
    let (mut files, mut programs) = (0, 0);
    let is = |name: &str, ends: &[&str]| name.rsplit_once('.').is_some_and(|(_, end)| ends.iter().any(|p| end.eq_ignore_ascii_case(p)));
    while let Some(Step { dir, depth, only, theirs, entry, root }) = todo.pop_front() {
        if is_too_slow(costs[root]) || !seen.insert(dir.clone()) {
            continue;
        }
        if !go(&x) {
            return (x, false);
        }
        let t = Instant::now();
        let list = std::fs::read_dir(&dir).map(|l| l.flatten().filter_map(|e| Some((e.file_name().into_string().ok()?, e.file_type().ok()?, e))).collect::<Vec<_>>());
        costs[root] = (costs[root].0 + 1, costs[root].1 + t.elapsed());
        let Ok(list) = list else { continue };
        let any = |ends: &[&str]| list.iter().any(|(n, k, _)| !k.is_dir() && is(n, ends));
        let (parts, runs) = (any(&["dll"]), any(&["exe"]));
        // Le dossier d'un logiciel : ses images et ses textes n'intéressent personne.
        let soft = !open.contains(&dir) && parts;
        if let Some(i) = entry.filter(|_| !open.contains(&dir) && runs && (parts || !any(PAPERS))) {
            x.all[i].aside = true;
        }
        let only = only || soft;
        let Some(text) = dir.to_str() else { continue };
        let theirs = theirs || homes.contains(&text.to_lowercase());
        let at = x.dirs.len() as u32;
        let before = x.all.len();
        x.dirs.push(text.into());
        let mut below = vec![];
        for (name, kind, e) in &list {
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
                let mut entry = None;
                if !only && files < MOST_FILES {
                    entry = Some(x.all.len());
                    x.add(at, name, Sort::Folder, when, false);
                    entry = entry.filter(|i| *i < x.all.len());
                    files += 1;
                }
                if depth > 0 {
                    let games = GAMES.contains(&low.as_str());
                    // Les jeux rangés chez Steam ne sont pas des morceaux de Steam.
                    let theirs = theirs && !games && low != "games";
                    below.push((when, Step { dir: dir.join(name), depth: depth - 1, only: only || games, theirs, entry, root }));
                }
                continue;
            }
            if is_program(name) {
                let p = plain(shown(name));
                if programs < MOST_PROGRAMS && !is_chore(&p) && !known.contains(&dir.join(name).to_string_lossy().to_lowercase()) {
                    // Dans les téléchargements, « Setup » est peut-être justement ce qu'on cherche.
                    x.add(at, name, Sort::Program, when, theirs || only && is_aside(&p));
                    programs += 1;
                }
            } else if !only && files < MOST_FILES && !is(name, PARTS) {
                x.add(at, name, Sort::File, when, is(name, CODE));
                files += 1;
            }
        }
        // Un dossier où rien n'a été noté n'a pas à rester.
        if x.all.len() == before {
            x.dirs.pop();
        }
        // Ce qui vient d'arriver est ce qu'on cherche le plus souvent.
        below.sort_by_key(|b| std::cmp::Reverse(b.0));
        todo.extend(below.into_iter().map(|b| b.1));
    }
    x.names.shrink_to_fit();
    x.plains.shrink_to_fit();
    x.all.shrink_to_fit();
    (x, true)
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
            // Morceau par morceau : Windows n'écrit pas ses chemins comme les autres.
            let known = [["Program Files", "Blender", "blender.exe"].iter().collect::<PathBuf>(), ["moi", "Downloads", "deja.exe"].iter().collect()].map(|p| self.0.join(p).to_string_lossy().to_lowercase()).into();
            let (x, whole) = walk(&[root("moi", false), root("Program Files", true), root("D", false)], &[self.0.join("moi").join("Downloads")].into(), &known, |_| true);
            assert!(whole);
            x
        }
    }
    impl Drop for Disk {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }
    const FILES: &[&str] = &[
        "moi/Desktop/Rufus.lnk", "moi/Downloads/rufus-4.6p.exe", "moi/Downloads/Setup.exe", "moi/Downloads/machin.dll", "moi/Downloads/facture EDF.pdf", "moi/Documents/Papiers/Facture mars.pdf", "moi/Documents/Papiers/État des lieux.docx", "moi/Documents/node_modules/truc/index.js", "moi/AppData/Local/x.exe", "moi/.cache/y.txt",
        "moi/Downloads/deja.exe", "moi/Documents/Cours/exercice.exe", "moi/Documents/Cours/leçon 1.pdf", "moi/Documents/code/rapport.h", "moi/Documents/code/Rapport.pdf",
        "D/Jeux/Galaxie/Engine/Binaries/Win64/CrashReportClient.exe", "D/Jeux/Galaxie/GX/Binaries/Win64/GX-Win64-Shipping.exe", "D/Jeux/Galaxie/GX/Binaries/Win64/x.dll", "D/Steam/steam.exe",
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
        assert_eq!(first("rocket"), Some(("Rocket Arena".into(), Sort::Program)));
        assert!(x.search("rocket", 6)[0].path.ends_with("start.exe"));
        assert_eq!(first("hades"), Some(("Hades".into(), Sort::Program)));
        assert_eq!(first("setup"), Some(("Setup".into(), Sort::Program)));
        assert_eq!(x.search("rufus", 6).iter().filter(|h| h.sort == Sort::Program).count(), 2);
        // Une lettre oubliée.
        assert_eq!(first("hwinf64"), Some(("HWiNFO64".into(), Sort::Program)));
        // Bien au fond du dossier du jeu, et sans son nom nulle part ailleurs.
        assert_eq!(first("galaxie"), Some(("GX".into(), Sort::Program)));
        // Un dossier qui porte ce nom chez tout le monde ne répond pas pour tout ce qu'il contient.
        assert!(x.search("jeux", 6).iter().all(|h| h.sort == Sort::Folder) && !x.search("jeux", 6).is_empty());
    }

    #[test]
    fn opens_the_software_before_its_folder() {
        let d = Disk::new(FILES);
        let x = d.index();
        let of = |t: &str, s: Sort| x.search(t, 6).into_iter().filter(|h| h.sort == s).map(|h| h.score).min().unwrap_or(99);
        // Le menu ajoute 3 à un logiciel, et 2 à un dossier ; à égalité, le logiciel gagne.
        for t in ["rocket", "rocket arena", "hwinfo"] {
            assert!(of(t, Sort::Program) + 3 <= of(t, Sort::Folder) + 2, "{t} : {} et {}", of(t, Sort::Program), of(t, Sort::Folder));
        }
        // Un dossier de cours avec un programme dedans reste un dossier.
        assert!(of("cours", Sort::Program) + 3 > of("cours", Sort::Folder) + 2);
    }

    #[test]
    fn gives_a_name_that_says_something() {
        for (path, name) in [
            ("D:\\Jeux\\Rocket Arena\\Binaries\\Win64\\Launcher.exe", "Rocket Arena"), ("D:\\Outils\\HWiNFO\\HWiNFO64.exe", "HWiNFO64"), ("D:\\Jeux\\Hades\\Hades-Win64-Shipping.exe", "Hades"),
            // Rien autour ne dit mieux : ni le disque, ni le nom de la personne.
            ("C:\\Users\\Camille\\Downloads\\start.bat", "start"), ("D:\\game.exe", "game"), ("C:\\Users\\Camille\\Documents\\Menu.pdf", "Menu.pdf"), ("C:\\Users\\Camille\\Desktop\\Main", "Main"),
        ] {
            assert_eq!(title(path), name, "{path}");
        }
    }

    #[test]
    fn knows_when_to_look_again() {
        let p = |t: &str, f: &[(bool, &str)]| patience(t, f.iter().copied());
        assert_eq!(p("galaxie", &[]), Patience::Nothing);
        assert_eq!(p("galaxie", &[(false, "D:\\Jeux\\Galaxy.exe")]), Patience::Nothing);
        assert_eq!(p("galaxie", &[(true, "C:\\Users\\a\\Downloads\\Galaxie.zip")]), Patience::Little);
        assert_eq!(p("galaxie", &[(true, "C:\\a\\Galaxie.zip"), (false, "D:\\Jeux\\Galaxie\\GX.exe")]), Patience::Found);
        // Une question pour internet, ou un mot à peine commencé.
        assert_eq!(p("recette des crepes bretonnes", &[]), Patience::Found);
        assert_eq!(p("ga", &[]), Patience::Found);
    }

    #[test]
    fn gives_up_on_a_drive_that_never_answers() {
        let s = Duration::from_secs;
        // Un disque dur ordinaire, un disque en ligne, et un qui vient seulement de se réveiller.
        assert!(!is_too_slow((20_000, s(200))) && is_too_slow((300, s(95))) && !is_too_slow((3, s(12))));
    }

    #[test]
    fn puts_papers_before_code() {
        let d = Disk::new(FILES);
        let names: Vec<String> = d.index().search("rapport", 6).into_iter().map(|h| h.name).collect();
        assert_eq!(names, ["Rapport.pdf", "rapport.h"]);
        let d = Disk::new(&["D/a/notes.txt", "D/b/notes.txt", "D/c/notes.txt", "D/d/notes.txt", "D/e/notes de cours.txt"]);
        assert_eq!(d.index().search("notes", 6).len(), 4);
    }

    #[test]
    fn knows_what_folders_say() {
        for (dir, says) in [("D:\\Jeux\\Rocket Arena\\Binaries\\Win64", "rocket arena"), ("C:\\Users\\Camille\\Downloads\\Outil", "outil"), ("C:\\Users\\Camille", ""), ("C:\\Program Files (x86)\\Steam\\steamapps\\common\\Hades", "hades"), ("D:\\", "")] {
            assert_eq!(around(dir), says, "{dir}");
        }
    }

    #[test]
    fn leaves_out_what_nobody_opens() {
        let d = Disk::new(FILES);
        let x = d.index();
        for f in ["deja.exe", "unins000.exe", "UnityCrashHandler64.exe", "machin.dll", "index.js", "x.exe", "y.txt", "lisezmoi.txt", "fond.png", "notice.pdf", "licence.txt", "blender.exe"] {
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
        let (mut left, mut most) = (6, 0);
        let (x, whole) = walk(&[Root { path: d.0.clone(), depth: 9, programs: false }], &HashSet::new(), &HashSet::new(), |x| {
            left -= 1;
            most = x.len();
            left > 0
        });
        // Ce qui est déjà trouvé n'est pas perdu, et se lit en cours de route.
        assert!(!whole && x.len() > 0 && most == x.len());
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

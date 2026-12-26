//! Habille la barre des tâches de Windows 11.
//!
//! Cette barre est dessinée par l'explorateur, qui ne propose aucun réglage pour la rendre transparente. GlassDesk passe
//! donc par l'interface de diagnostic de Windows, celle des outils de développement de Microsoft : l'explorateur charge
//! cette bibliothèque, qui trouve le fond de la barre et change seulement son pinceau.
//! Si GlassDesk se ferme, même brutalement, la barre redevient normale.
#![cfg(windows)]

mod groupe;
mod ilot;
mod musique;
mod panneaux;
mod plan;
mod porte;
mod verre;
#[allow(warnings)]
mod liens {
    include!(concat!(env!("OUT_DIR"), "/liens.rs"));
}
use ilot::{Island, Wish};
use liens::*;
use porte::Door;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::Mutex;
use windows_core::{implement, w, IInspectable, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT, PCWSTR};

/// Le nom sous lequel l'explorateur demande cette bibliothèque. Le même est écrit dans `src/win/barre.rs`.
const ID: GUID = GUID::from_u128(0x6d3f1a52_9c0e_4b7e_a1d4_5b0c7e2f8a31);
/// Fenêtre invisible qui reçoit les réglages. Son nom change avec ce que cette bibliothèque sait faire.
#[cfg(not(feature = "suivante"))]
const CLASS: PCWSTR = w!("GlassDeskBarre10");
#[cfg(feature = "suivante")]
const CLASS: PCWSTR = w!("GlassDeskBarre11");
/// Nouveau réglage : l'aspect (premier octet), le voile (deuxième) et les options (troisième), puis le numéro du programme GlassDesk.
const SET: u32 = WM_APP + 1;
/// Un GlassDesk vient de se fermer.
const GONE: u32 = WM_APP + 2;
/// Une version plus récente de cette bibliothèque va prendre la place : Windows n'en accepte qu'une à la fois.
const LEAVE: u32 = WM_APP + 3;
/// Le volume vient de changer, de 0 à 100 : à montrer un instant.
const VOLUME: u32 = WM_APP + 4;
/// Amener une fenêtre devant : celle du lecteur, après un clic sur la pochette.
const FRONT: u32 = WM_APP + 6;
/// Les minuteries : morceaux en attente, avancée de la musique, volume à effacer, et bouton Démarrer à retrouver.
const WAIT: usize = 1;
const BEAT: usize = 2;
const HUSH: usize = 3;
const SEEK: usize = 4;

#[derive(Clone, Copy, PartialEq)]
struct State {
    /// 0 : normale. 1 : transparente. 2 : verre dépoli. 3 : îlot de verre autour des applications.
    look: u8,
    /// Voile noir, de 0 (rien) à 255.
    veil: u8,
    /// 1 : les icônes grossissent sous la souris. 2 : du verre à droite aussi. 4 : la musique à gauche.
    /// 8 : le bouton Démarrer ouvre le menu de GlassDesk, quel que soit l'aspect.
    options: u8,
    owner: u32,
}
/// La barre de Windows, telle quelle.
const PLAIN: State = State { look: 0, veil: 0, options: 0, owner: 0 };
static STATE: Mutex<State> = Mutex::new(PLAIN);

fn state() -> State {
    *STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// Ce que GlassDesk change dans la barre.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Le fond lui-même.
    Fill,
    /// Le trait qui l'entoure.
    Line,
    /// Le trait au bord de l'écran, rangé ailleurs.
    Edge,
    /// La pastille derrière une application, visible quand elle est ouverte ou survolée.
    Pill,
}

/// Un morceau de la barre, avec ce qu'il faudra rendre à Windows.
struct Piece {
    key: u64,
    kind: Kind,
    what: UIElement,
    fill: RefCell<Option<Brush>>,
    opacity: Cell<f64>,
    round: Cell<CornerRadius>,
    /// Quelque chose a été changé.
    touched: Cell<bool>,
    /// Le pinceau posé par GlassDesk, et pour quel réglage.
    ours: RefCell<Option<(State, Brush)>>,
    island: RefCell<Option<Rc<Island>>>,
    door: RefCell<Option<Rc<Door>>>,
}

/// Ce que chaque fil d'affichage de l'explorateur connaît : ces objets ne se touchent que depuis leur fil.
#[derive(Default)]
struct Here {
    window: HWND,
    pieces: HashMap<u64, Rc<Piece>>,
    /// Annoncés, mais pas encore accrochés à une barre : c'est le cas quand un écran se branche.
    waiting: Vec<Waiting>,
    /// Annoncés partis, à vérifier dans un instant : Windows déplace parfois un morceau sans l'enlever.
    leaving: Vec<(u64, u32)>,
    /// Les derniers pinceaux posés ici, pour ne jamais les prendre pour ceux de Windows.
    made: Vec<Brush>,
}
struct Waiting {
    key: u64,
    kind: Kind,
    what: UIElement,
    tries: u32,
}
thread_local!(static HERE: RefCell<Here> = RefCell::default());

impl Piece {
    fn apply(&self, s: State) -> Result<()> {
        match self.kind {
            Kind::Fill => {
                self.open_door(s.options & 8 != 0);
                self.paint(s)
            }
            Kind::Line | Kind::Edge => {
                // Visible alors qu'il devrait être caché : Windows vient de le remettre, à cette valeur.
                let now = self.what.Opacity()?;
                if now > 0.0 {
                    self.opacity.set(now);
                }
                if s.look != 0 {
                    self.touched.set(true);
                    self.what.SetOpacity(0.0)
                } else if self.touched.replace(false) {
                    self.what.SetOpacity(self.opacity.get())
                } else {
                    Ok(())
                }
            }
            Kind::Pill => {
                let (b, on) = (self.what.cast::<Border>()?, s.look == 3);
                if self.touched.replace(on) == on {
                    return Ok(());
                }
                if on {
                    self.round.set(b.CornerRadius()?);
                }
                let r = 11.0;
                b.SetCornerRadius(if on { CornerRadius { TopLeft: r, TopRight: r, BottomRight: r, BottomLeft: r } } else { self.round.get() })
            }
        }
    }

    fn paint(&self, s: State) -> Result<()> {
        let shape = self.what.cast::<Shape>()?;
        let (now, ours) = (shape.Fill().ok(), self.ours.try_borrow().ok().and_then(|o| o.clone()));
        let kept = ours.as_ref().is_some_and(|(_, b)| now.as_ref() == Some(b));
        // Un pinceau de Windows : il finissait de dessiner la barre, ou il change de thème. C'est celui-là qu'il faudra rendre.
        let made_here = HERE.with(|h| h.try_borrow().is_ok_and(|h| now.as_ref().is_some_and(|b| h.made.contains(b))));
        if !kept && !made_here && now.is_some() {
            if let Ok(mut f) = self.fill.try_borrow_mut() {
                *f = now;
            }
        }
        if s.look == 0 {
            if !self.touched.replace(false) {
                return Ok(());
            }
            self.island(None);
            if let Ok(mut o) = self.ours.try_borrow_mut() {
                *o = None;
            }
            match self.fill.try_borrow().ok().and_then(|f| f.clone()) {
                Some(b) => shape.SetFill(&b)?,
                None => shape.cast::<DependencyObject>()?.ClearValue(&Shape::FillProperty()?)?,
            }
            return self.what.SetOpacity(self.opacity.get());
        }
        self.touched.set(true);
        // Rien n'a changé : le même pinceau reste, sinon la barre clignoterait.
        if let Some((_, b)) = ours.filter(|(o, _)| (o.look, o.veil) == (s.look, s.veil)) {
            // Au démarrage de l'explorateur, l'îlot n'a peut-être pas encore trouvé sa place.
            if s.look == 3 {
                self.island(Some(s));
            }
            return if kept { Ok(()) } else { shape.SetFill(&b) };
        }
        let black = |a: u8| Color { A: a, R: 0, G: 0, B: 0 };
        let veil = s.veil as f64 / 255.0;
        let b: Brush = match s.look {
            2 => verre::blur(0.10 + 0.75 * veil, 120)?,
            3 => verre::blur(0.05, 40)?,
            _ => SolidColorBrush::CreateInstanceWithColor(black(s.veil))?.cast()?,
        };
        self.island(Some(s).filter(|s| s.look == 3));
        let _old = HERE.with(|h| {
            let mut h = h.try_borrow_mut().ok()?;
            h.made.push(b.clone());
            (h.made.len() > 24).then(|| h.made.remove(0))
        });
        shape.SetFill(&b)?;
        if let Ok(mut o) = self.ours.try_borrow_mut() {
            *o = Some((s, b));
        }
        // L'îlot se montre lui-même, quand il sait où sont les applications.
        if s.look == 3 { Ok(()) } else { self.what.SetOpacity(self.opacity.get()) }
    }

    /// Prend les clics du bouton Démarrer, ou les rend à Windows.
    fn open_door(&self, on: bool) {
        let old = self.door.try_borrow().ok().and_then(|d| d.clone());
        if on != old.is_some() {
            let new = on.then(|| Door::new(self.key, &self.what).ok().map(Rc::new)).flatten();
            if let Ok(mut d) = self.door.try_borrow_mut() {
                *d = new;
            }
            old.iter().for_each(|d| d.end());
        }
        with_door(self.key, |d| d.measure(false));
    }

    /// Fait apparaître l'îlot, ou le retire.
    fn island(&self, s: Option<State>) {
        let old = self.island.try_borrow().ok().and_then(|i| i.clone());
        let Some(s) = s else {
            if let Some(i) = old {
                if let Ok(mut s) = self.island.try_borrow_mut() {
                    *s = None;
                }
                i.end();
            }
            return;
        };
        let i = old.or_else(|| {
            let i = Rc::new(Island::new(self.key, &self.what).ok()?);
            if let Ok(mut s) = self.island.try_borrow_mut() {
                *s = Some(i.clone());
            }
            Some(i)
        });
        if let Some(i) = i {
            i.set(Wish { veil: s.veil as f32 / 255.0, grow: s.options & 1 != 0, side: s.options & 2 != 0, music: s.options & 4 != 0 });
        }
    }
}

/// Retrouve l'îlot d'une barre, s'il est toujours là. Rien n'est tenu pendant que `f` travaille.
pub(crate) fn with_island(key: u64, f: impl FnOnce(&Island)) {
    let p = HERE.with(|h| h.try_borrow().ok().and_then(|h| h.pieces.get(&key).cloned()));
    let i = p.and_then(|p| p.island.try_borrow().ok().and_then(|i| i.clone()));
    if let Some(i) = i {
        f(&i);
    }
}

/// Retrouve de même le calque du bouton Démarrer.
pub(crate) fn with_door(key: u64, f: impl FnOnce(&Door)) {
    let p = HERE.with(|h| h.try_borrow().ok().and_then(|h| h.pieces.get(&key).cloned()));
    let d = p.and_then(|p| p.door.try_borrow().ok().and_then(|d| d.clone()));
    if let Some(d) = d {
        f(&d);
    }
}

/// Les textes d'une annonce : à nous (1), à Windows (2), ou on ne sait pas encore (0).
pub(crate) static TEXTS: AtomicU8 = AtomicU8::new(0);
/// À appeler à la fin de chaque annonce. Windows donne ses textes (type, nom, provenance) à celui qui l'écoute, qui doit les libérer :
/// « we are giving ownership of these strings to the callback », dit le code public de XAML, `LiveVisualTree.cpp`. Oubliés, ils
/// s'entassent. Par prudence, les premières annonces servent à vérifier que Windows ne les libère pas lui-même : il redonnerait alors
/// vite les mêmes adresses.
pub(crate) fn free_texts(e: &VisualElement) {
    static FIRST: Mutex<Vec<usize>> = Mutex::new(vec![]);
    match TEXTS.load(Ordering::Relaxed) {
        1 => {
            for t in [&e.Type, &e.Name, &e.SrcInfo.FileName, &e.SrcInfo.Hash] {
                drop(ManuallyDrop::into_inner(unsafe { std::ptr::read(t) }));
            }
        }
        2 => {}
        _ if e.Type.is_empty() => {}
        _ => {
            let Ok(mut all) = FIRST.try_lock() else { return };
            let at = e.Type.as_ptr() as usize;
            if all.contains(&at) {
                TEXTS.store(2, Ordering::Relaxed);
            } else if all.len() < 256 {
                all.push(at);
            } else {
                TEXTS.store(1, Ordering::Relaxed);
            }
        }
    }
}

/// Windows cesse d'annoncer ce qu'il dessine.
pub(crate) fn unlink() {
    let all = std::mem::take(&mut *LINKS.lock().unwrap_or_else(|e| e.into_inner()));
    std::thread::spawn(move || {
        for Shared((service, watcher)) in all {
            let _ = unsafe { service.UnadviseVisualTreeChange(&watcher) };
        }
    });
}

/// Regarde de nouveau où est le bouton Démarrer, dans ce temps-là. `again` : une fois de plus, de moins en moins souvent, et pas
/// sans fin. Renvoie combien de fois de suite.
pub(crate) fn seek(ms: u32, again: bool) -> u32 {
    thread_local!(static TRIES: Cell<u32> = const { Cell::new(0) });
    let n = if again { TRIES.get() + 1 } else { 0 };
    TRIES.set(n);
    if n < 12 {
        let _ = unsafe { SetTimer(Some(window()), SEEK, ms + 60 * n, None) };
    }
    n
}

/// Les barres de ce fil, une par écran.
fn bars() -> Vec<u64> {
    HERE.with(|h| h.try_borrow().map(|h| h.pieces.iter().filter(|(_, p)| p.kind == Kind::Fill).map(|(k, _)| *k).collect()).unwrap_or_default())
}
fn each_island(f: impl Fn(&Island)) {
    bars().into_iter().for_each(|k| with_island(k, &f));
}

/// Ce morceau est-il à habiller ? `None` : trop tôt pour le dire, Windows n'a pas fini de le construire.
/// Les vignettes des fenêtres ont un fond qui porte le même nom, et la recherche ou l'horloge des pastilles : rien de tout cela ne change.
fn is_ours(kind: Kind, what: &UIElement) -> Option<bool> {
    if kind == Kind::Pill {
        let up = what.cast().and_then(|d: DependencyObject| VisualTreeHelper::GetParent(&d)).ok()?;
        return Some(ilot::class(&up).starts_with("Taskbar."));
    }
    if !is_in_bar(kind, what) {
        return None;
    }
    // Sans pinceau, on ne saurait pas quoi rendre à Windows.
    what.cast::<Shape>().and_then(|s| s.Fill()).ok().map(|_| true)
}
fn is_in_bar(kind: Kind, what: &UIElement) -> bool {
    let back = if kind == Kind::Edge { Ok(what.clone()) } else { ilot::above(what, "Taskbar.TaskbarBackground") };
    back.and_then(|b| ilot::above(&b, "Taskbar.TaskbarFrame")).is_ok()
}

/// Retient ce morceau tel que Windows l'a fait, puis l'habille.
fn adopt(key: u64, kind: Kind, what: UIElement) {
    let p = Rc::new(Piece {
        key,
        kind,
        fill: RefCell::new(None),
        opacity: Cell::new(what.Opacity().unwrap_or(1.0)),
        round: Cell::default(),
        what,
        touched: Cell::new(false),
        ours: RefCell::new(None),
        island: RefCell::new(None),
        door: RefCell::new(None),
    });
    HERE.with(|h| {
        if let Ok(mut h) = h.try_borrow_mut() {
            h.pieces.insert(key, p.clone());
        }
    });
    let _ = p.apply(state());
    if kind == Kind::Fill {
        window();
    }
}

/// Reprend les morceaux qui attendaient. Ceux qui n'ont rejoint aucune barre en trois secondes sont oubliés.
fn adopt_waiting() {
    let all = HERE.with(|h| h.try_borrow_mut().map(|mut h| std::mem::take(&mut h.waiting)).unwrap_or_default());
    let mut rest = vec![];
    for mut w in all {
        w.tries += 1;
        let last = w.tries >= 75;
        match is_ours(w.kind, &w.what) {
            Some(true) => adopt(w.key, w.kind, w.what),
            Some(false) => {}
            None if !last => rest.push(w),
            None if w.kind != Kind::Pill && is_in_bar(w.kind, &w.what) => adopt(w.key, w.kind, w.what),
            None => {}
        }
    }
    HERE.with(|h| {
        if let Ok(mut h) = h.try_borrow_mut() {
            h.waiting.append(&mut rest);
        }
    });
}

/// Lâche les morceaux vraiment partis, rendus comme Windows les avait faits : ils peuvent resservir.
/// Un écran débranché emporte ainsi sa barre et son îlot.
fn let_go() {
    let due: Vec<(u64, Rc<Piece>)> = HERE.with(|h| {
        let Ok(mut h) = h.try_borrow_mut() else { return vec![] };
        h.leaving.iter_mut().for_each(|l| l.1 += 1);
        let keys: Vec<u64> = h.leaving.iter().filter(|l| l.1 >= 5).map(|l| l.0).collect();
        h.leaving.retain(|l| l.1 < 5);
        keys.into_iter().filter_map(|k| h.pieces.get(&k).map(|p| (k, p.clone()))).collect()
    });
    for (key, p) in due {
        if p.what.cast::<FrameworkElement>().and_then(|f| f.IsLoaded()).unwrap_or(false) {
            continue;
        }
        let _ = p.apply(PLAIN);
        let _old = HERE.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.pieces.remove(&key)));
    }
}

/// Rien n'est tenu pendant qu'on change un élément : Windows peut rappeler cette bibliothèque avant d'avoir fini.
fn apply_here() {
    let s = state();
    let all: Vec<Rc<Piece>> = HERE.with(|h| h.try_borrow().map(|h| h.pieces.values().cloned().collect()).unwrap_or_default());
    for p in all {
        let _ = p.apply(s);
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        SET => {
            let s = State { look: wp.0 as u8, veil: (wp.0 >> 8) as u8, options: (wp.0 >> 16) as u8, owner: lp.0 as u32 };
            let old = std::mem::replace(&mut *STATE.lock().unwrap_or_else(|e| e.into_inner()), s);
            if old.owner != s.owner {
                watch(hwnd, s.owner);
            }
            apply_here();
            LRESULT(1)
        }
        GONE => {
            let mut s = STATE.lock().unwrap_or_else(|e| e.into_inner());
            // Un GlassDesk plus récent a pu prendre le relais.
            if s.owner == lp.0 as u32 {
                *s = PLAIN;
                drop(s);
                apply_here();
                musique::forget();
            }
            LRESULT(0)
        }
        LEAVE => {
            LEFT.store(true, Ordering::Relaxed);
            *STATE.lock().unwrap_or_else(|e| e.into_inner()) = PLAIN;
            apply_here();
            // Libérés hors de l'emprunt : cela peut rappeler cette bibliothèque.
            let _old = HERE.with(|h| h.try_borrow_mut().map(|mut h| std::mem::take(&mut *h)).ok());
            unlink();
            let _ = DestroyWindow(hwnd);
            LRESULT(1)
        }
        WM_COPYDATA => {
            let ok = lp.0 != 0 && musique::receive(wp.0 as isize, &*(lp.0 as *const COPYDATASTRUCT));
            if ok {
                each_island(|i| i.sing());
                match musique::pace() {
                    Some(ms) => drop(SetTimer(Some(hwnd), BEAT, ms, None)),
                    None => drop(KillTimer(Some(hwnd), BEAT)),
                }
            }
            LRESULT(ok as isize)
        }
        VOLUME => {
            musique::set_volume(Some(wp.0.min(100) as u8));
            each_island(|i| i.run());
            SetTimer(Some(hwnd), HUSH, 1500, None);
            LRESULT(1)
        }
        FRONT => {
            // L'explorateur a reçu le clic : Windows le laisse faire, alors qu'il refuse parfois à GlassDesk.
            let ok = musique::wants_player() && SetForegroundWindow(HWND(wp.0 as *mut _)).as_bool();
            LRESULT(ok as isize)
        }
        WM_TIMER if wp.0 == HUSH => {
            let _ = KillTimer(Some(hwnd), HUSH);
            musique::set_volume(None);
            each_island(|i| i.run());
            LRESULT(0)
        }
        WM_TIMER if wp.0 == SEEK => {
            let _ = KillTimer(Some(hwnd), SEEK);
            bars().into_iter().for_each(|k| with_door(k, |d| d.measure(true)));
            LRESULT(0)
        }
        WM_TIMER if wp.0 == BEAT => {
            each_island(|i| i.beat());
            LRESULT(0)
        }
        WM_TIMER => {
            adopt_waiting();
            let_go();
            if HERE.with(|h| h.try_borrow().is_ok_and(|h| h.waiting.is_empty() && h.leaving.is_empty())) {
                let _ = KillTimer(Some(hwnd), WAIT);
            }
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

/// Demande à Windows de prévenir quand GlassDesk se ferme.
unsafe fn watch(hwnd: HWND, pid: u32) {
    unsafe extern "system" fn gone(at: *mut c_void, _: bool) {
        let (hwnd, pid) = *Box::from_raw(at as *mut (isize, u32));
        let _ = PostMessageW(Some(HWND(hwnd as *mut _)), GONE, WPARAM(0), LPARAM(pid as isize));
    }
    let Ok(p) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) else {
        // Déjà parti.
        let _ = PostMessageW(Some(hwnd), GONE, WPARAM(0), LPARAM(pid as isize));
        return;
    };
    let mut wait = HANDLE::default();
    let at = Box::into_raw(Box::new((hwnd.0 as isize, pid)));
    if RegisterWaitForSingleObject(&mut wait, p, Some(gone), Some(at as *const _), INFINITE, WT_EXECUTEONLYONCE).is_err() {
        drop(Box::from_raw(at));
        let _ = CloseHandle(p);
    }
}

fn me() -> HINSTANCE {
    let mut m = HMODULE::default();
    unsafe {
        let _ = GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN, PCWSTR(me as *const () as *const u16), &mut m);
    }
    HINSTANCE(m.0)
}

/// La fenêtre invisible de ce fil, ouverte la première fois.
fn window() -> HWND {
    let h = HERE.with(|h| h.try_borrow().map(|h| h.window).unwrap_or_default());
    if !h.0.is_null() {
        return h;
    }
    let w = unsafe { open_window() };
    HERE.with(|h| {
        if let Ok(mut h) = h.try_borrow_mut() {
            h.window = w;
        }
    });
    w
}

unsafe fn open_window() -> HWND {
    let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me(), lpszClassName: CLASS, ..Default::default() };
    RegisterClassW(&class);
    let h = CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(me()), None).unwrap_or_default();
    watch(h, state().owner);
    h
}

#[implement(IVisualTreeServiceCallback2)]
struct Watcher {
    tools: IXamlDiagnostics,
}

impl Watcher_Impl {
    fn seen(&self, _link: &ParentChildRelation, e: &VisualElement, gone: bool) {
        if LEFT.load(Ordering::Relaxed) {
            return;
        }
        #[cfg(feature = "essai")]
        note(_link, e, gone);
        // Appelé pour chaque élément dessiné par l'explorateur : les noms sont comparés sans être copiés.
        let is = |b: &windows_core::BSTR, t: &str| b.len() == t.len() && b.iter().zip(t.bytes()).all(|(a, b)| *a == b as u16);
        // Déjà connu ? Windows annonce parfois deux fois le même morceau, ou le déplace.
        enum Known {
            Not,
            Waiting,
            Dressed(Rc<Piece>),
            Leaving,
        }
        // Rien n'est libéré pendant l'emprunt : `_old` ne l'est qu'à la fin.
        let (known, _old) = HERE.with(|h| {
            let Ok(mut h) = h.try_borrow_mut() else { return (Known::Not, None) };
            h.leaving.retain(|l| l.0 != e.Handle);
            let at = h.waiting.iter().position(|w| w.key == e.Handle);
            match (gone, h.pieces.get(&e.Handle).cloned()) {
                (true, Some(_)) => {
                    h.leaving.push((e.Handle, 0));
                    (Known::Leaving, None)
                }
                (true, None) => (Known::Not, at.map(|i| h.waiting.swap_remove(i))),
                (false, Some(p)) => (Known::Dressed(p), None),
                (false, None) => (if at.is_some() { Known::Waiting } else { Known::Not }, None),
            }
        });
        match known {
            Known::Not if gone => return,
            Known::Not => {}
            Known::Waiting => return,
            Known::Dressed(p) => {
                let _ = p.apply(state());
                return;
            }
            Known::Leaving => {
                let _ = unsafe { SetTimer(Some(window()), WAIT, 40, None) };
                return;
            }
        }
        // Ce morceau est-il à habiller ?
        let kind = if is(&e.Name, "BackgroundFill") {
            Kind::Fill
        } else if is(&e.Name, "BackgroundStroke") {
            Kind::Line
        } else if is(&e.Name, "ScreenEdgeStroke") {
            Kind::Edge
        } else if is(&e.Name, "BackgroundElement") && is(&e.Type, "Windows.UI.Xaml.Controls.Border") {
            Kind::Pill
        } else {
            return;
        };
        let Ok(what) = unsafe { self.tools.GetIInspectableFromHandle(e.Handle) }.and_then(|i: IInspectable| i.cast::<UIElement>()) else { return };
        match is_ours(kind, &what) {
            Some(true) => return adopt(e.Handle, kind, what),
            Some(false) => return,
            None => {}
        }
        let added = HERE.with(|h| {
            h.try_borrow_mut().is_ok_and(|mut h| {
                h.waiting.push(Waiting { key: e.Handle, kind, what, tries: 0 });
                true
            })
        });
        if added {
            let _ = unsafe { SetTimer(Some(window()), WAIT, 40, None) };
        }
    }
}

impl IVisualTreeServiceCallback_Impl for Watcher_Impl {
    fn OnVisualTreeChange(&self, link: &ParentChildRelation, e: &VisualElement, how: VisualMutationType) -> Result<()> {
        self.seen(link, e, how == Remove);
        free_texts(e);
        Ok(())
    }
}
impl IVisualTreeServiceCallback2_Impl for Watcher_Impl {
    fn OnElementStateChanged(&self, _: u64, _: VisualElementState, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
}

/// Note dans un fichier tout ce que Windows annonce, pour les essais.
#[cfg(feature = "essai")]
fn note(link: &ParentChildRelation, e: &VisualElement, gone: bool) {
    use std::io::Write;
    static FILE: Mutex<Option<(std::fs::File, std::time::Instant)>> = Mutex::new(None);
    let mut f = FILE.lock().unwrap_or_else(|e| e.into_inner());
    if f.is_none() {
        *f = std::fs::File::create("C:\\Users\\Public\\glassdesk-arbre.txt").ok().map(|f| (f, std::time::Instant::now()));
    }
    let Some((f, t)) = f.as_mut() else { return };
    let _ = writeln!(f, "{} {:?} {} {:x} dans {:x} {} #{}", t.elapsed().as_millis(), std::thread::current().id(), if gone { "-" } else { "+" }, e.Handle, link.Parent, *e.Type, *e.Name);
}

// ---------------- Chargement par l'explorateur ----------------

struct Shared<T>(T);
unsafe impl<T> Send for Shared<T> {}
/// Elle a cédé sa place : ce que l'explorateur dessine encore ne la regarde plus.
static LEFT: AtomicBool = AtomicBool::new(false);
/// Les liens avec ce que Windows dessine, à rompre pour céder la place : un par demande d'entrée. Plusieurs GlassDesk ont pu frapper
/// avant que ce programme ouvre.
static LINKS: Mutex<Vec<Link>> = Mutex::new(vec![]);
type Link = Shared<(IVisualTreeService3, IVisualTreeServiceCallback)>;

#[implement(IObjectWithSite)]
struct Entry;

impl IObjectWithSite_Impl for Entry_Impl {
    fn SetSite(&self, site: Ref<IUnknown>) -> Result<()> {
        let Some(site) = site.as_ref() else { return Ok(()) };
        let (service, tools): (IVisualTreeService3, IXamlDiagnostics) = (site.cast()?, site.cast()?);
        // Le premier réglage arrive avec le chargement : rien n'est jamais montré à moitié habillé.
        if let Ok(b) = unsafe { tools.GetInitializationData() } {
            let n: Vec<isize> = b.to_string().split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if panneaux::is_here() {
                panneaux::begin(&n);
            } else if let [look, veil, owner, options] = n[..] {
                *STATE.lock().unwrap_or_else(|e| e.into_inner()) = State { look: look as u8, veil: veil as u8, options: options as u8, owner: owner as u32 };
            }
        }
        LEFT.store(false, Ordering::Relaxed);
        // Depuis un autre fil : appelée d'ici, cette fonction attendrait le fil qui l'attend.
        let all = Shared((service, tools));
        std::thread::spawn(move || {
            let all = all;
            let (service, tools) = all.0;
            let w: IVisualTreeServiceCallback2 = if panneaux::is_here() { panneaux::Watcher { tools }.into() } else { Watcher { tools }.into() };
            if let Ok(w) = w.cast::<IVisualTreeServiceCallback>() {
                let _ = unsafe { service.AdviseVisualTreeChange(&w) };
                LINKS.lock().unwrap_or_else(|e| e.into_inner()).push(Shared((service, w)));
            }
        });
        Ok(())
    }
    fn GetSite(&self, _: *const GUID, _: *mut *mut c_void) -> Result<()> {
        Err(HRESULT(0x80004001u32 as i32).into())
    }
}

#[implement(IClassFactory)]
struct Factory;

impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, _: Ref<IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        let e: IObjectWithSite = Entry.into();
        unsafe { e.query(iid, out) }.ok()
    }
    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}

/// # Safety
/// Appelée par Windows, avec des adresses valables.
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(class: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if *class != ID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let f: IClassFactory = Factory.into();
    f.query(iid, out)
}

/// L'explorateur ne doit jamais la décharger : des éléments de la barre s'en servent.
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    HRESULT(1)
}

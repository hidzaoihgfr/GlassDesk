//! Le haut des dossiers, l'accueil, la galerie et le volet « Détails ». L'explorateur les dessine avec une bibliothèque plus récente que
//! celle de la barre des tâches, mais qui sait faire pareil : Windows annonce chaque morceau, et quelques fonds deviennent du verre. Ce
//! qui est écrit n'est ni lu ni touché.
use crate::liens::*;
use crate::verre::{light_up, Glass};
use crate::winui::*;
use crate::{attente, is_on, me, safely};
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU8, AtomicUsize, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows_core::{implement, w, IInspectable, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT, PCSTR, PCWSTR};

/// Le nom sous lequel l'explorateur demande cette bibliothèque pour ses morceaux.
const ID: GUID = GUID::from_u128(0x2b8e6c14_7d35_4f0a_9c62_e1a47f5d3b90);
const CLASS: PCWSTR = w!("GlassDeskDossiersFil");
/// Regarder ce qu'il y a de nouveau dans cette fenêtre, et y revenir un peu plus tard.
const AGAIN: u32 = WM_APP + 1;
/// Tout rendre à Windows.
const GIVE: u32 = WM_APP + 2;
/// Tout rendre, et ne plus rien suivre.
const FORGET: u32 = WM_APP + 3;
/// Lâcher ce qui a servi à regarder.
const RELEASE: u32 = WM_APP + 4;
#[cfg(feature = "essai")]
const DUMP: u32 = WM_APP + 30;

// ---------------- Ce qui change ----------------

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// La barre d'adresse et la recherche : une plaque de verre, que la souris éclaire.
    Plate,
    /// Le champ où l'adresse s'écrit : le même arrondi que sa plaque.
    Field,
    /// Un bouton : des coins plus ronds.
    Button,
    /// La bande de l'adresse : un verre à peine plus clair, le même que l'onglet qui s'y rattache.
    Band,
    /// Le fond de l'onglet ouvert, puis son liseré.
    Tab,
    TabEdge,
}
fn kind(name: &[u16]) -> Option<Kind> {
    // Appelé pour chaque morceau : les noms sont comparés sans être copiés.
    let is = |t: &str| name.len() == t.len() && name.iter().zip(t.bytes()).all(|(a, b)| *a == b as u16);
    const NAMES: [(&str, Kind); 6] = [
        ("PART_LayoutRoot", Kind::Plate),
        ("BorderElement", Kind::Field),
        ("AppBarButtonInnerBorder", Kind::Button),
        ("NavigationBarControlGrid", Kind::Band),
        ("SelectedBackgroundPath", Kind::Tab),
        ("TabContainer", Kind::TabEdge),
    ];
    NAMES.iter().find(|n| is(n.0)).map(|n| n.1)
}
const PLATE: f64 = 10.0;
const BUTTON: f64 = 8.0;
/// La clarté de la bande de l'adresse.
const BAND: Color = white(14);
/// Le liseré de l'onglet ouvert, du haut vers le bas.
const EDGE: [Color; 2] = [white(118), white(46)];

fn round(r: f64) -> CornerRadius {
    CornerRadius { TopLeft: r, TopRight: r, BottomRight: r, BottomLeft: r }
}
const fn white(a: u8) -> Color {
    Color { A: a, R: 255, G: 255, B: 255 }
}
fn class(e: &DependencyObject) -> String {
    e.cast::<IInspectable>().and_then(|i| i.GetRuntimeClassName()).map(|n| n.to_string()).unwrap_or_default()
}
/// L'un de ses parents porte-t-il ce nom ? Pas plus haut que nécessaire.
fn is_in(e: &DependencyObject, name: &str) -> bool {
    let mut at = e.clone();
    for _ in 0..8 {
        let Ok(up) = VisualTreeHelper::GetParent(&at) else { return false };
        if up.cast::<FrameworkElement>().and_then(|f| f.Name()).is_ok_and(|n| n == *name) {
            return true;
        }
        at = up;
    }
    false
}

/// Un morceau, avec ce qu'il faudra rendre à Windows.
struct Piece {
    kind: Kind,
    what: DependencyObject,
    /// Chaque chose changée, et ce que c'était. `None` : Windows n'avait rien mis lui-même.
    was: RefCell<Vec<(DependencyProperty, Option<IInspectable>)>>,
    pane: RefCell<Option<Pane>>,
}
impl Piece {
    /// Retient ce qu'il y avait là, la première fois.
    fn keep(&self, p: &DependencyProperty) -> Result<()> {
        let old = self.what.ReadLocalValue(p)?;
        let old = (old != DependencyProperty::UnsetValue()?).then_some(old);
        if let Ok(mut w) = self.was.try_borrow_mut() {
            if !w.iter().any(|(q, _)| q == p) {
                w.push((p.clone(), old));
            }
        }
        Ok(())
    }
    fn bend(&self, r: f64) -> Result<()> {
        if let Ok(b) = self.what.cast::<Border>() {
            self.keep(&Border::CornerRadiusProperty()?)?;
            b.SetCornerRadius(round(r))
        } else {
            self.keep(&Grid::CornerRadiusProperty()?)?;
            self.what.cast::<Grid>()?.SetCornerRadius(round(r))
        }
    }
    fn dress(&self) -> Result<()> {
        match self.kind {
            Kind::Button => self.bend(BUTTON),
            Kind::Plate => {
                self.bend(PLATE)?;
                self.plate()
            }
            Kind::Field => {
                self.bend(PLATE)?;
                // Le champ de l'adresse se montre par-dessus sa plaque : il n'en a pas besoin d'une deuxième.
                if is_in(&self.what, "FileExplorerSearchBox") {
                    self.plate()?;
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }
    fn plate(&self) -> Result<()> {
        let new = Pane::new(&self.what)?;
        if let Ok(mut p) = self.pane.try_borrow_mut() {
            *p = Some(new);
        }
        Ok(())
    }
    fn undress(&self) {
        let pane = self.pane.try_borrow_mut().ok().and_then(|mut p| p.take());
        if let Some(p) = pane {
            p.end();
        }
        let was = self.was.try_borrow_mut().map(|mut w| std::mem::take(&mut *w)).unwrap_or_default();
        for (p, old) in was {
            let _ = match old {
                Some(v) => self.what.SetValue(&p, &v),
                None => self.what.ClearValue(&p),
            };
        }
    }
}

/// Une plaque de verre. Elle prend la taille d'un élément et la suit.
struct Pane {
    glass: Glass,
    /// Là où elle est dessinée : une feuille ajoutée tout au fond de ce morceau, ou le fond lui-même.
    host: UIElement,
    room: Option<Panel>,
    /// Là où la souris l'éclaire.
    over: UIElement,
    hooks: [i64; 3],
}
impl Pane {
    fn new(on: &DependencyObject) -> Result<Pane> {
        let room = on.cast::<Panel>().ok();
        let (host, over): (UIElement, UIElement) = match &room {
            Some(p) => {
                let sheet = Border::new()?;
                sheet.SetIsHitTestVisible(false)?;
                let f: FrameworkElement = sheet.cast()?;
                Grid::SetRowSpan(&f, 24)?;
                Grid::SetColumnSpan(&f, 24)?;
                p.Children()?.InsertAt(0, &sheet)?;
                (sheet.cast()?, on.cast()?)
            }
            None => (on.cast()?, VisualTreeHelper::GetParent(on)?.cast()?),
        };
        let glass = Glass::new(&ElementCompositionPreview::GetElementVisual(&host)?.Compositor()?, PLATE as f32, 1.1, 0.25)?;
        ElementCompositionPreview::SetElementChildVisual(&host, &glass.root)?;
        glass.follow(&host)?;
        // `lit` : la lumière s'allume, s'éteint, ou suit seulement la souris.
        let mouse = |lit: Option<bool>| {
            let (halo, aim) = (glass.halo(), glass.aim());
            PointerEventHandler::new(move |on, e| {
                if let (Some(Ok(on)), Some(e)) = (on.as_ref().map(|o| o.cast::<UIElement>()), e.as_ref()) {
                    if let Ok(p) = e.GetCurrentPoint(&on).and_then(|p| p.Position()) {
                        aim(p);
                    }
                }
                if let Some(lit) = lit {
                    let _ = light_up(&halo, lit);
                }
                Ok(())
            })
        };
        let hooks = [over.PointerEntered(&mouse(Some(true)))?, over.PointerExited(&mouse(Some(false)))?, over.PointerMoved(&mouse(None))?];
        Ok(Pane { glass, host, room, over, hooks })
    }
    fn end(&self) {
        let _ = self.over.RemovePointerEntered(self.hooks[0]);
        let _ = self.over.RemovePointerExited(self.hooks[1]);
        let _ = self.over.RemovePointerMoved(self.hooks[2]);
        // Vidée d'abord : sur un simple fond, Windows ne veut pas toujours la lâcher.
        let _ = self.glass.root.Children().and_then(|c| c.RemoveAll());
        let _ = ElementCompositionPreview::SetElementChildVisual(&self.host, None);
        if let Some(all) = self.room.as_ref().and_then(|p| p.Children().ok()) {
            let mut at = 0;
            if all.IndexOf(&self.host, &mut at).unwrap_or(false) {
                let _ = all.RemoveAt(at);
            }
        }
    }
}

/// Une couleur de Windows, changée sur place : tout ce qui s'en sert suit, même plus tard. Ce qu'il y voulait est retenu.
///
/// Jamais le pinceau lui-même : Windows retient le dernier avec lequel il a dessiné un bord arrondi, sans vérifier qu'il existe encore. Un
/// pinceau ôté ou libéré, et l'explorateur tombe à l'image suivante.
enum Ink {
    Brush { brush: SolidColorBrush, theirs: Arc<Mutex<Color>>, spy: i64 },
    /// Une étape d'un dégradé.
    Stop { stop: GradientStop, theirs: Color },
}
/// Un fond gris sombre et opaque cacherait le verre : il s'efface. Une couleur vive devient blanche.
fn better(c: Color) -> Option<Color> {
    let (low, high) = (c.R.min(c.G).min(c.B), c.R.max(c.G).max(c.B));
    // Seulement le gris des dossiers : les menus et les bulles d'aide ont le leur, à peine plus clair, et en ont besoin.
    if c.A == 255 && low >= 0x17 && high <= 0x1c {
        return Some(Color { A: 0, ..c });
    }
    (c.A == 255 && high - low > 60).then_some(white(236))
}
impl Ink {
    fn adopt(brush: SolidColorBrush, new: Color) -> Result<Ink> {
        let theirs = Arc::new(Mutex::new(brush.Color()?));
        let last = theirs.clone();
        let back = DependencyPropertyChangedCallback::new(move |on, _| {
            if let Some(Ok(b)) = on.as_ref().map(|o| o.cast::<SolidColorBrush>()) {
                let now = b.Color()?;
                if now != new {
                    if let Ok(mut t) = last.try_lock() {
                        *t = now;
                    }
                    b.SetColor(new)?;
                }
            }
            Ok(())
        });
        let spy = brush.cast::<DependencyObject>()?.RegisterPropertyChangedCallback(&SolidColorBrush::ColorProperty()?, &back)?;
        brush.SetColor(new)?;
        Ok(Ink::Brush { brush, theirs, spy })
    }
    fn give_back(&self) {
        match self {
            Ink::Brush { brush, theirs, spy } => {
                if let (Ok(d), Ok(p)) = (brush.cast::<DependencyObject>(), SolidColorBrush::ColorProperty()) {
                    let _ = d.UnregisterPropertyChangedCallback(&p, *spy);
                }
                if let Ok(t) = theirs.try_lock() {
                    let _ = brush.SetColor(*t);
                }
            }
            Ink::Stop { stop, theirs } => drop(stop.SetColor(*theirs)),
        }
    }
}
/// Le fond de ce morceau, s'il en a un.
fn back_of(e: &DependencyObject) -> Option<Brush> {
    if let Ok(p) = e.cast::<Panel>() {
        p.Background().ok()
    } else if let Ok(b) = e.cast::<Border>() {
        b.Background().ok()
    } else if let Ok(c) = e.cast::<ContentPresenter>() {
        c.Background().ok()
    } else {
        e.cast::<Control>().ok()?.Background().ok()
    }
}
/// Change la couleur de ce pinceau, si ce n'est pas déjà fait.
fn tint(b: SolidColorBrush, new: Color) -> Option<()> {
    if HERE.with(|h| h.try_borrow().map_or(true, |h| h.inks.iter().any(|i| matches!(i, Ink::Brush { brush, .. } if *brush == b)))) {
        return Some(());
    }
    let ink = Ink::adopt(b, new).ok()?;
    HERE.with(|h| h.try_borrow_mut().map(|mut h| h.inks.push(ink)).ok())
}
/// Les couleurs de ce morceau : celles de l'onglet et de sa bande, et tout fond qui cacherait le verre. `None` : rien à changer, ou Windows ne
/// l'a pas encore peint.
fn recolor(e: &DependencyObject, kind: Option<Kind>) -> Option<()> {
    match kind {
        Some(Kind::Band) => tint(back_of(e)?.cast().ok()?, BAND),
        Some(Kind::Tab) => tint(e.cast::<Shape>().ok()?.Fill().ok()?.cast().ok()?, BAND),
        Some(Kind::TabEdge) => {
            let b: GradientBrush = e.cast::<Grid>().ok()?.BorderBrush().ok()?.cast().ok()?;
            let all = b.GradientStops().ok()?;
            for i in 0..all.Size().ok()? {
                let stop = all.GetAt(i).ok()?;
                if HERE.with(|h| h.try_borrow().map_or(true, |h| h.inks.iter().any(|i| matches!(i, Ink::Stop { stop: s, .. } if *s == stop)))) {
                    continue;
                }
                let theirs = stop.Color().ok()?;
                stop.SetColor(EDGE[(i > 0) as usize]).ok()?;
                let _ = HERE.with(|h| h.try_borrow_mut().map(|mut h| h.inks.push(Ink::Stop { stop, theirs })));
            }
            Some(())
        }
        _ => {
            let b: SolidColorBrush = back_of(e)?.cast().ok()?;
            tint(b.clone(), better(b.Color().ok()?)?)
        }
    }
}

// ---------------- Les morceaux de chaque fenêtre ----------------

/// Le morceau qui contient tous les autres.
#[derive(Clone)]
struct Top {
    what: DependencyObject,
    /// S'est-il déjà montré ? Tout neuf, il n'est pas encore là, mais il arrive.
    seen: bool,
    since: Instant,
}
fn highest(e: &DependencyObject) -> DependencyObject {
    let mut at = e.clone();
    while let Ok(up) = VisualTreeHelper::GetParent(&at) {
        at = up;
    }
    at
}
/// Une nouvelle partie de la fenêtre. Seulement depuis son fil.
fn welcome(e: &DependencyObject) {
    let what = highest(e);
    let w = window();
    let new = HERE.with(|h| {
        h.try_borrow_mut().is_ok_and(|mut h| {
            let new = !h.tops.iter().any(|t| t.what == what);
            if new {
                h.tops.push(Top { what: what.clone(), seen: false, since: Instant::now() });
            }
            new
        })
    });
    if !new || w.0.is_null() {
        return;
    }
    count();
    let at = w.0 as isize;
    let again = move || {
        let _ = unsafe { PostMessageW(Some(HWND(at as *mut _)), AGAIN, WPARAM(0), LPARAM(0)) };
    };
    again();
    // Dès qu'elle se montre vraiment.
    if let Ok(f) = e.cast::<FrameworkElement>() {
        let _ = f.Loaded(&RoutedEventHandler::new(move |_, _| {
            again();
            Ok(())
        }));
    }
}
/// Ce que chaque fil d'affichage connaît : ces objets ne se touchent que depuis leur fil.
#[derive(Default)]
struct Here {
    window: HWND,
    /// Chaque partie de la fenêtre : le haut, l'accueil, le volet « Détails ».
    tops: Vec<Top>,
    pieces: HashMap<usize, Rc<Piece>>,
    inks: Vec<Ink>,
    /// Combien de fois regarder encore : Windows n'a pas toujours fini de tout poser.
    left: u32,
}
// Jamais libéré à la fin du fil : à ce moment-là, l'affichage de Windows n'est déjà plus là pour reprendre ses objets.
thread_local!(static HERE: RefCell<ManuallyDrop<Here>> = RefCell::default());
/// La fenêtre invisible de chaque fil, et combien de parties il connaît.
static THREADS: Mutex<Vec<(isize, usize)>> = Mutex::new(vec![]);
fn threads() -> Vec<(isize, usize)> {
    THREADS.lock().unwrap_or_else(|e| e.into_inner()).clone()
}

fn window() -> HWND {
    let h = HERE.with(|h| h.try_borrow().map(|h| h.window).unwrap_or_default());
    if !h.0.is_null() {
        return h;
    }
    let w = unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(me()), None).unwrap_or_default()
    };
    HERE.with(|h| h.try_borrow_mut().map(|mut h| h.window = w).ok());
    if !w.0.is_null() {
        THREADS.lock().unwrap_or_else(|e| e.into_inner()).push((w.0 as isize, 0));
    }
    w
}
/// Combien de parties sont connues, tous fils confondus.
pub fn known() -> usize {
    threads().iter().map(|t| t.1).sum()
}
fn count() {
    let (w, n) = HERE.with(|h| h.try_borrow().map(|h| (h.window.0 as isize, h.tops.len())).unwrap_or_default());
    if let Some(t) = THREADS.lock().unwrap_or_else(|e| e.into_inner()).iter_mut().find(|t| t.0 == w) {
        t.1 = n;
    }
}
unsafe extern "system" fn on_message(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        AGAIN => {
            // Tout de suite, puis de moins en moins souvent.
            HERE.with(|h| h.try_borrow_mut().map(|mut h| h.left = 4).ok());
            safely(look);
            SetTimer(Some(h), 1, 150, None);
        }
        WM_TIMER => {
            let left = HERE.with(|h| h.try_borrow_mut().map(|mut h| (h.left = h.left.saturating_sub(1), h.left).1).unwrap_or(0));
            if left == 0 {
                let _ = KillTimer(Some(h), 1);
            } else {
                SetTimer(Some(h), 1, 400 * (4 - left), None);
            }
            safely(look);
        }
        GIVE => safely(give_back),
        FORGET => safely(let_go),
        RELEASE => safely(|| release(h)),
        #[cfg(feature = "essai")]
        DUMP => safely(dump),
        WM_NCDESTROY => {
            THREADS.lock().unwrap_or_else(|e| e.into_inner()).retain(|t| t.0 != h.0 as isize);
            return DefWindowProcW(h, msg, wp, lp);
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    LRESULT(1)
}
fn is_here(e: &DependencyObject) -> bool {
    e.cast::<FrameworkElement>().and_then(|f| f.IsLoaded()).unwrap_or(false)
}
/// Regarde tous les morceaux de ce fil, et habille ceux qui ne le sont pas encore.
fn look() {
    // Ceux d'une partie fermée, comme l'accueil quand on l'a quitté, ne sont plus retenus. Lâchés hors de l'emprunt : cela peut rappeler
    // cette bibliothèque.
    let (tops, _old) = HERE.with(|h| {
        let Ok(mut h) = h.try_borrow_mut() else { return Default::default() };
        let h = &mut **h;
        let (mut stay, mut gone): (Vec<Top>, Vec<Top>) = (vec![], vec![]);
        for mut t in std::mem::take(&mut h.tops) {
            // Rangée depuis dans un morceau plus grand, elle est peut-être déjà connue sous ce nom.
            let (here, what) = (is_here(&t.what), highest(&t.what));
            t.seen |= here;
            let stays = (here || !t.seen && t.since.elapsed() < Duration::from_secs(20)) && !stay.iter().any(|s| s.what == what);
            if stays {
                stay.push(Top { what, ..t });
            } else {
                gone.push(t);
            }
        }
        let (keep, drop): (HashMap<_, _>, HashMap<_, _>) = std::mem::take(&mut h.pieces).into_iter().partition(|(_, p)| is_here(&p.what));
        (h.tops, h.pieces) = (stay.clone(), keep);
        (stay, (gone, drop))
    });
    count();
    if is_on() {
        tops.iter().for_each(|t| walk(&t.what, 0));
    }
}
fn walk(e: &DependencyObject, deep: u32) {
    meet(e);
    if deep < 90 {
        for i in 0..VisualTreeHelper::GetChildrenCount(e).unwrap_or(0) {
            if let Ok(c) = VisualTreeHelper::GetChild(e, i) {
                walk(&c, deep + 1);
            }
        }
    }
}
fn meet(e: &DependencyObject) {
    let kind = e.cast::<FrameworkElement>().and_then(|f| f.Name()).ok().and_then(|n| kind(&n));
    recolor(e, kind);
    let Some(kind) = kind.filter(|k| matches!(k, Kind::Plate | Kind::Field | Kind::Button)) else { return };
    let key = e.as_raw() as usize;
    if HERE.with(|h| h.try_borrow().map_or(true, |h| h.pieces.contains_key(&key))) {
        return;
    }
    // Les morceaux de l'adresse portent le même nom qu'elle.
    if kind == Kind::Plate && !VisualTreeHelper::GetParent(e).is_ok_and(|p| class(&p).ends_with(".AddressBarControl")) {
        return;
    }
    let p = Rc::new(Piece { kind, what: e.clone(), was: RefCell::default(), pane: RefCell::default() });
    let _old = HERE.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.pieces.insert(key, p.clone())));
    let r = p.dress();
    #[cfg(feature = "essai")]
    if let Err(e) = &r {
        crate::say(&format!("un morceau résiste : {} {e}", class(&p.what)));
    }
    if r.is_err() {
        // À moitié fait, ce serait pire que rien.
        p.undress();
    }
}
/// La dernière fenêtre de ce fil se ferme : plus rien n'y est retenu.
pub fn let_go() {
    give_back();
    let (w, _tops) = HERE.with(|h| h.try_borrow_mut().map(|mut h| (std::mem::take(&mut h.window), std::mem::take(&mut h.tops))).unwrap_or_default());
    if !w.0.is_null() {
        let _ = unsafe { DestroyWindow(w) };
        // Après : un regard qui vient de finir n'a plus personne à qui le dire.
        release(w);
    }
}
/// Chaque morceau de ce fil redevient comme Windows l'avait fait.
fn give_back() {
    let (pieces, inks) = HERE.with(|h| h.try_borrow_mut().map(|mut h| (std::mem::take(&mut h.pieces), std::mem::take(&mut h.inks))).unwrap_or_default());
    pieces.values().for_each(|p| p.undress());
    inks.iter().for_each(Ink::give_back);
}
fn each_thread(msg: u32) {
    for (t, _) in threads() {
        let _ = unsafe { PostMessageW(Some(HWND(t as *mut _)), msg, WPARAM(0), LPARAM(0)) };
    }
}
/// Éteint : tout est rendu.
pub fn give_all() {
    each_thread(GIVE);
}
/// Une version plus récente prend la place : plus rien n'est suivi.
pub fn leave() {
    LEFT.store(true, SeqCst);
    each_thread(FORGET);
}
static LEFT: AtomicBool = AtomicBool::new(false);
pub fn stay() {
    LEFT.store(false, SeqCst);
}
/// Une fenêtre a changé de dossier ou d'onglet : de nouveaux morceaux y sont peut-être.
pub fn look_again() {
    each_thread(AGAIN);
}

// ---------------- Ce que Windows annonce ----------------

/// Il ne sert qu'à trouver les parties des fenêtres déjà ouvertes, le temps d'un regard.
#[implement(IVisualTreeServiceCallback2)]
struct Watcher {
    tools: IXamlDiagnostics,
}
impl Watcher_Impl {
    fn seen(&self, e: &VisualElement) {
        // Ce qui loge une partie de la fenêtre. Les noms sont comparés sans être copiés.
        const HOST: &str = "Microsoft.UI.Xaml.Hosting.DesktopWindowXamlSource";
        if e.Type.len() != HOST.len() || !e.Type.iter().zip(HOST.bytes()).all(|(a, b)| *a == b as u16) {
            return;
        }
        let Ok(host) = unsafe { self.tools.GetIInspectableFromHandle(e.Handle) }.and_then(|i: IInspectable| i.cast::<DesktopWindowXamlSource>()) else { return };
        follow(&host);
        if crate::fenetres::has_folder() {
            VISITED.lock().unwrap_or_else(|e| e.into_inner()).push(unsafe { GetCurrentThreadId() });
        }
        if let (Ok(c), true) = (host.Content().and_then(|c| c.cast()), crate::fenetres::is_mine()) {
            welcome(&c);
        }
    }
}
impl IVisualTreeServiceCallback_Impl for Watcher_Impl {
    fn OnVisualTreeChange(&self, _: &ParentChildRelation, e: &VisualElement, how: VisualMutationType) -> Result<()> {
        if how != Remove && is_on() {
            safely(|| self.seen(e));
        }
        free_texts(e);
        Ok(())
    }
}
impl IVisualTreeServiceCallback2_Impl for Watcher_Impl {
    fn OnElementStateChanged(&self, _: u64, _: VisualElementState, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
}
/// Windows donne ses textes à celui qui l'écoute, qui doit les libérer. Par prudence, les premières annonces servent à vérifier qu'il ne
/// les libère pas lui-même : il redonnerait alors vite les mêmes adresses.
fn free_texts(e: &VisualElement) {
    static WHOSE: AtomicU8 = AtomicU8::new(0);
    static FIRST: Mutex<Vec<usize>> = Mutex::new(vec![]);
    match WHOSE.load(SeqCst) {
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
                WHOSE.store(2, SeqCst);
            } else if all.len() < 256 {
                all.push(at);
            } else {
                WHOSE.store(1, SeqCst);
            }
        }
    }
}

// ---------------- Les parties à venir ----------------

/// La fonction de Windows par laquelle une nouvelle partie reçoit son contenu. 0 : pas encore trouvée.
static THEIRS: AtomicUsize = AtomicUsize::new(0);
/// Les prochaines parties s'annonceront d'elles-mêmes, sur leur fil et dès leur naissance : plus besoin de regarder.
fn follow(host: &DesktopWindowXamlSource) {
    if THEIRS.load(SeqCst) != 0 {
        return;
    }
    unsafe {
        let table = *(host.as_raw() as *const *mut IDesktopWindowXamlSource_Vtbl);
        let slot = &raw mut (*table).SetContent as *mut usize;
        let (mut old, mut last) = (PAGE_PROTECTION_FLAGS(0), PAGE_PROTECTION_FLAGS(0));
        if VirtualProtect(slot as *const _, 8, PAGE_READWRITE, &mut old).is_ok() {
            THEIRS.store(slot.read_volatile(), SeqCst);
            slot.write_volatile(set_content as *const () as usize);
            let _ = VirtualProtect(slot as *const _, 8, old, &mut last);
        }
    }
}
pub fn follows() -> bool {
    THEIRS.load(SeqCst) != 0
}
unsafe extern "system" fn set_content(host: *mut c_void, what: *mut c_void) -> HRESULT {
    type F = unsafe extern "system" fn(*mut c_void, *mut c_void) -> HRESULT;
    let r = std::mem::transmute::<usize, F>(THEIRS.load(SeqCst))(host, what);
    if r.is_ok() && !what.is_null() && !LEFT.load(SeqCst) {
        safely(|| {
            if let (Some(e), true) = (UIElement::from_raw_borrowed(&what), crate::fenetres::is_mine()) {
                if let Ok(e) = e.cast() {
                    welcome(&e);
                }
            }
        });
    }
    r
}

// ---------------- Le lien avec Windows ----------------

struct Shared<T>(T);
unsafe impl<T> Send for Shared<T> {}
type Used = (isize, Shared<(IVisualTreeService3, IVisualTreeServiceCallback)>);
/// Ce qui a servi à regarder, et le fil qui doit le lâcher.
static USED: Mutex<Vec<Used>> = Mutex::new(vec![]);
fn release(h: HWND) {
    let mine: Vec<Used> = {
        let mut all = USED.lock().unwrap_or_else(|e| e.into_inner());
        let (mine, rest) = std::mem::take(&mut *all).into_iter().partition(|u| u.0 == h.0 as isize);
        *all = rest;
        mine
    };
    if mine.is_empty() {
        return;
    }
    for (_, Shared((service, w))) in &mine {
        let _ = unsafe { service.UnadviseVisualTreeChange(w) };
    }
    drop(mine);
    finish();
}
/// Les fils vus pendant ce regard.
static VISITED: Mutex<Vec<u32>> = Mutex::new(vec![]);
/// Se débranche, et lâche ce qui a servi à regarder. C'est le fil de la fenêtre qui le fait : d'ailleurs, Windows pourrait être justement en
/// train de nous annoncer un morceau, et ne supporte pas que plus personne n'écoute. Et si une partie s'est fermée pendant ce temps, ses
/// derniers morceaux ne tiennent plus que par là, et ne peuvent être détruits que sur leur fil.
fn part_ways(used: (IVisualTreeService3, IVisualTreeServiceCallback)) {
    let seen = std::mem::take(&mut *VISITED.lock().unwrap_or_else(|e| e.into_inner()));
    let alone = |used: &(IVisualTreeService3, IVisualTreeServiceCallback)| {
        let _ = unsafe { used.0.UnadviseVisualTreeChange(&used.1) };
    };
    // Rien n'était encore dessiné ainsi : rien n'est retenu.
    if seen.is_empty() {
        alone(&used);
        return finish();
    }
    let here: Vec<(u32, isize, usize)> = threads().into_iter().map(|(w, n)| (unsafe { GetWindowThreadProcessId(HWND(w as *mut _), None) }, w, n)).collect();
    let whole = seen.iter().all(|t| here.iter().any(|h| h.0 == *t));
    match here.iter().filter(|h| seen.contains(&h.0)).max_by_key(|h| h.2) {
        Some((_, w, _)) if whole => {
            USED.lock().unwrap_or_else(|e| e.into_inner()).push((*w, Shared(used)));
            if unsafe { PostMessageW(Some(HWND(*w as *mut _)), RELEASE, WPARAM(0), LPARAM(0)) }.is_err() {
                // Fermé à l'instant, sans avoir pu le faire.
                let lost: Vec<Used> = std::mem::take(&mut *USED.lock().unwrap_or_else(|e| e.into_inner()));
                lost.iter().for_each(|(_, Shared(u))| alone(u));
                if !lost.is_empty() {
                    std::mem::forget(lost);
                    finish();
                }
            }
        }
        // Un de ces fils n'est plus là pour le faire : mieux vaut un peu de mémoire retenue qu'un explorateur qui tombe.
        _ => {
            alone(&used);
            std::mem::forget(used);
            finish();
        }
    }
}
/// Demande à Windows ce qu'il dessine, le temps d'un regard. `done` : prévenu quand c'est fini.
///
/// Jamais plus : tant que quelqu'un l'écoute, Windows garde en mémoire tout ce que contenait chaque fenêtre fermée, une vingtaine de
/// mégaoctets, et ne les rend pas. `false` : une fenêtre finit de se fermer, c'est à redemander.
pub fn glance(done: HWND, msg: u32) -> bool {
    match attente::begin() {
        attente::Start::Go => {}
        attente::Start::Already => return true,
        attente::Start::Later => return false,
    }
    DONE.store(done.0 as isize, SeqCst);
    SAY.store(msg, SeqCst);
    if !attach() {
        finish();
    }
    true
}
static DONE: AtomicIsize = AtomicIsize::new(0);
static SAY: AtomicU32 = AtomicU32::new(0);
fn finish() {
    attente::end();
    let _ = unsafe { PostMessageW(Some(HWND(DONE.load(SeqCst) as *mut _)), SAY.load(SeqCst), WPARAM(0), LPARAM(0)) };
}
/// `false` : trop tôt, rien n'est encore dessiné ainsi.
fn attach() -> bool {
    type Attach = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> HRESULT;
    const NOBODY: HRESULT = HRESULT(0x80070490u32 as i32);
    let mut path = [0u16; 520];
    unsafe {
        GetModuleFileNameW(Some(HMODULE(me().0)), &mut path);
        for (m, name) in crate::peinture::modules() {
            if name != "microsoft.internal.frameworkudk.dll" {
                continue;
            }
            let Some(f) = GetProcAddress(m, PCSTR(c"InitializeXamlDiagnosticsEx".as_ptr() as *const u8)) else { continue };
            let f: Attach = std::mem::transmute(f);
            // Chaque nom sans réponse prend un instant : il y en a rarement plus d'un de pris.
            for name in (1..=8).map(|i| format!("WinUIVisualDiagConnection{i}")) {
                let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
                let r = f(PCWSTR(wide.as_ptr()), GetCurrentProcessId(), PCWSTR::null(), PCWSTR(path.as_ptr()), ID, PCWSTR::null());
                if r != NOBODY {
                    #[cfg(feature = "essai")]
                    crate::say(&format!("branché sur {name} : {:#010x}", r.0));
                    if r.is_ok() {
                        return true;
                    }
                    break;
                }
            }
        }
    }
    false
}

#[implement(IObjectWithSite)]
struct Entry;
impl IObjectWithSite_Impl for Entry_Impl {
    fn SetSite(&self, site: Ref<IUnknown>) -> Result<()> {
        let Some(site) = site.as_ref() else { return Ok(()) };
        // Depuis un autre fil : appelée d'ici, cette fonction attendrait le fil qui l'attend.
        let all = Shared((site.cast::<IVisualTreeService3>()?, site.cast::<IXamlDiagnostics>()?));
        std::thread::spawn(move || {
            let all = all;
            let (service, tools) = all.0;
            let w: IVisualTreeServiceCallback2 = Watcher { tools }.into();
            if let Ok(w) = w.cast::<IVisualTreeServiceCallback>() {
                // Windows annonce tout ce qui est déjà là avant de rendre la main.
                let _ = unsafe { service.AdviseVisualTreeChange(&w) };
                part_ways((service, w));
            } else {
                finish();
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
/// L'explorateur ne doit jamais la décharger : il s'en sert pour dessiner.
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    HRESULT(1)
}

// ---------------- Essais : de quoi ces morceaux sont faits ----------------

#[cfg(feature = "essai")]
pub fn dump_all() {
    each_thread(DUMP);
}
#[cfg(feature = "essai")]
fn dump() {
    let (pieces, inks, tops) = HERE.with(|h| {
        let h = h.borrow();
        let mut tops: Vec<DependencyObject> = vec![];
        for p in h.pieces.values() {
            let mut at = p.what.clone();
            while let Ok(up) = VisualTreeHelper::GetParent(&at) {
                at = up;
            }
            if !tops.contains(&at) {
                tops.push(at);
            }
        }
        (h.pieces.len(), h.inks.iter().map(|i| match i {
            Ink::Brush { theirs, .. } => *theirs.lock().unwrap(),
            Ink::Stop { theirs, .. } => *theirs,
        }).map(|c| format!("{:02x}{:02x}{:02x}{:02x}", c.A, c.R, c.G, c.B)).collect::<Vec<_>>(), tops)
    });
    crate::say(&format!("=== fil {:?} : {pieces} morceaux, couleurs changées {inks:?}, {} racines", std::thread::current().id(), tops.len()));
    let mut t = String::new();
    for d in &tops {
        tree(d, 0, &mut t);
    }
    crate::say(&t);
}
#[cfg(feature = "essai")]
fn tree(e: &DependencyObject, depth: usize, out: &mut String) {
    let kind = class(e);
    let mut l = format!("{}{}", " ".repeat(depth), kind.strip_prefix("Microsoft.UI.Xaml.").unwrap_or(&kind));
    if let Ok(f) = e.cast::<FrameworkElement>() {
        l += &format!("#{} {:.0}x{:.0}", f.Name().unwrap_or_default(), f.ActualWidth().unwrap_or(0.0), f.ActualHeight().unwrap_or(0.0));
    }
    if let Some(b) = back_of(e) {
        l += &format!(" fond {}", b.cast::<SolidColorBrush>().and_then(|b| b.Color()).map(|c| format!("{:02x}{:02x}{:02x}{:02x}", c.A, c.R, c.G, c.B)).unwrap_or("autre".into()));
    }
    *out += &l;
    *out += "\r\n";
    for i in 0..VisualTreeHelper::GetChildrenCount(e).unwrap_or(0) {
        if let Ok(c) = VisualTreeHelper::GetChild(e, i) {
            tree(&c, depth + 1, out);
        }
    }
}

//! Les notifications et le panneau de l'heure. Un autre programme de Windows les dessine, « ShellExperienceHost ». Comme pour la
//! barre, Windows annonce chaque morceau : quelques fonds deviennent du verre, et tout le reste, ce qui est écrit compris, n'est ni
//! lu ni touché. Éteint, ou si GlassDesk s'arrête, chaque morceau redevient comme Windows l'avait fait.
use crate::liens::*;
use crate::verre::{blur, Glass};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::OnceLock;
use windows_core::{implement, w, IInspectable, Interface, Result, BSTR, PCWSTR};

/// Est-on dans ce programme-là, ou dans l'explorateur ?
pub fn is_here() -> bool {
    static HERE: OnceLock<bool> = OnceLock::new();
    *HERE.get_or_init(|| std::env::current_exe().is_ok_and(|p| p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("ShellExperienceHost.exe"))))
}

/// Fenêtre invisible qui reçoit les réglages. Son nom change avec ce que cette bibliothèque sait faire. Le même est écrit dans
/// `src/win/panneaux.rs`.
const CLASS: PCWSTR = w!("GlassDeskPanneaux1");
/// Allumé ou non, puis de quoi surveiller GlassDesk.
const SET: u32 = WM_APP + 1;
/// Ce GlassDesk vient de se fermer.
const GONE: u32 = WM_APP + 2;
/// Une version plus récente de cette bibliothèque va prendre la place.
const LEAVE: u32 = WM_APP + 3;
#[cfg(feature = "essai")]
const DUMP: u32 = WM_APP + 30;

static ON: AtomicBool = AtomicBool::new(false);
/// Le GlassDesk surveillé.
static OWNER: AtomicIsize = AtomicIsize::new(0);

/// L'arrondi du verre, et celui des notifications rangées dessus.
const ROUND: f64 = 14.0;
const TILE: f64 = 10.0;

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Le fond d'une notification qui arrive, de la liste ou du calendrier.
    Glass,
    /// Celui d'une notification rangée dans la liste : un verre plus clair, posé sur l'autre.
    Tile,
    /// Un fond opaque, posé par-dessus : il s'efface.
    Clear,
    /// Ce qui entoure une notification qui arrive, ses textes compris : toujours sombre, même si Windows est en clair.
    Dark,
}
fn kind(name: &BSTR) -> Option<Kind> {
    // Appelé pour chaque élément : les noms sont comparés sans être copiés.
    let is = |t: &str| name.len() == t.len() && name.iter().zip(t.bytes()).all(|(a, b)| *a == b as u16);
    let any = |all: &[&str]| all.iter().any(|t| is(t));
    if any(&["ToastBackgroundBorder", "ToastBackgroundBorder2", "NotificationCenterGrid", "CalendarCenterGrid"]) {
        Some(Kind::Glass)
    } else if is("ItemOpaquePlating") {
        Some(Kind::Tile)
    } else if any(&["RevealGrid", "RevealGrid2"]) {
        Some(Kind::Dark)
    } else if any(&["CalendarHeaderMinimizedOverlay", "CalendarControlScrollViewer", "FocusGrid"]) {
        Some(Kind::Clear)
    } else {
        None
    }
}

/// Un morceau, avec ce qu'il faudra rendre à Windows.
struct Piece {
    kind: Kind,
    what: DependencyObject,
    /// Chaque chose changée, et ce que c'était. `None` : Windows n'avait rien mis lui-même.
    was: RefCell<Vec<(DependencyProperty, Option<IInspectable>)>>,
    pane: RefCell<Option<Pane>>,
    on: Cell<bool>,
}
impl Piece {
    /// Retient ce qu'il y avait là, la première fois.
    fn keep(&self, p: DependencyProperty) -> Result<()> {
        let old = self.what.ReadLocalValue(&p)?;
        let old = (old != DependencyProperty::UnsetValue()?).then_some(old);
        if let Ok(mut w) = self.was.try_borrow_mut() {
            if !w.iter().any(|(q, _)| *q == p) {
                w.push((p, old));
            }
        }
        Ok(())
    }
    fn dress(&self) -> Result<()> {
        if self.on.replace(true) {
            return Ok(());
        }
        if matches!(self.kind, Kind::Glass | Kind::Dark) {
            let f: FrameworkElement = self.what.cast()?;
            self.keep(FrameworkElement::RequestedThemeProperty()?)?;
            f.SetRequestedTheme(ElementTheme::Dark)?;
        }
        if self.kind == Kind::Dark {
            return Ok(());
        }
        let round = |r: f64| CornerRadius { TopLeft: r, TopRight: r, BottomRight: r, BottomLeft: r };
        let ink = match self.kind {
            Kind::Glass => blur(0.18, 200)?,
            Kind::Tile => white(0.07)?.cast()?,
            _ => white(0.0)?.cast()?,
        };
        let r = round(if self.kind == Kind::Glass { ROUND } else { TILE });
        if let Ok(b) = self.what.cast::<Border>() {
            self.keep(Border::BackgroundProperty()?)?;
            b.SetBackground(&ink)?;
            if self.kind != Kind::Clear {
                self.keep(Border::CornerRadiusProperty()?)?;
                self.keep(Border::BorderBrushProperty()?)?;
                b.SetCornerRadius(r)?;
                b.SetBorderBrush(&white(if self.kind == Kind::Tile { 0.10 } else { 0.0 })?)?;
            }
        } else if let Ok(g) = self.what.cast::<Grid>() {
            self.keep(Panel::BackgroundProperty()?)?;
            g.cast::<Panel>()?.SetBackground(&ink)?;
            if self.kind != Kind::Clear {
                self.keep(Grid::CornerRadiusProperty()?)?;
                self.keep(Grid::BorderBrushProperty()?)?;
                g.SetCornerRadius(r)?;
                g.SetBorderBrush(&white(if self.kind == Kind::Tile { 0.10 } else { 0.0 })?)?;
            }
        } else if let Ok(c) = self.what.cast::<Control>() {
            self.keep(Control::BackgroundProperty()?)?;
            c.SetBackground(&ink)?;
        }
        if self.kind == Kind::Glass {
            let new = Pane::new(&self.what)?;
            if let Ok(mut p) = self.pane.try_borrow_mut() {
                *p = Some(new);
            }
        }
        Ok(())
    }
    fn undress(&self) {
        if !self.on.replace(false) {
            return;
        }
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
    fn set(&self, on: bool) {
        if !on {
            self.undress();
        } else if self.dress().is_err() {
            // À moitié fait, ce serait pire que rien.
            self.undress();
        }
    }
}

/// Une plaque de verre. Elle prend la taille d'un élément et la suit.
struct Pane {
    _glass: Glass,
    /// Là où elle est dessinée : une feuille ajoutée tout au fond de ce panneau, ou le fond lui-même.
    host: UIElement,
    room: Option<Panel>,
    /// Là où la souris l'éclaire.
    over: UIElement,
    hooks: [i64; 2],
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
                // Jusqu'aux bords : par-dessus la marge intérieure et le trait que Windows laisse autour.
                if let Ok(g) = p.cast::<Grid>() {
                    let (a, b) = (g.Padding().unwrap_or_default(), g.BorderThickness().unwrap_or_default());
                    f.SetMargin(Thickness { Left: -a.Left - b.Left, Top: -a.Top - b.Top, Right: -a.Right - b.Right, Bottom: -a.Bottom - b.Bottom })?;
                }
                p.Children()?.InsertAt(0, &sheet)?;
                (sheet.cast()?, on.cast()?)
            }
            // Le fond d'une notification : ses textes sont à côté de lui, dans le même parent.
            None => (on.cast()?, VisualTreeHelper::GetParent(on)?.cast()?),
        };
        let glass = Glass::new(&ElementCompositionPreview::GetElementVisual(&host)?.Compositor()?, ROUND as f32)?;
        ElementCompositionPreview::SetElementChildVisual(&host, &glass.root)?;
        glass.follow(&host, &over)?;
        let light = |lit: bool| {
            let halo = glass.halo();
            PointerEventHandler::new(move |_, _| {
                let _ = crate::verre::light_up(&halo, lit);
                Ok(())
            })
        };
        let hooks = [over.PointerEntered(&light(true))?, over.PointerExited(&light(false))?];
        Ok(Pane { _glass: glass, host, room, over, hooks })
    }
    fn end(&self) {
        let _ = self.over.RemovePointerEntered(self.hooks[0]);
        let _ = self.over.RemovePointerExited(self.hooks[1]);
        let _ = ElementCompositionPreview::SetElementChildVisual(&self.host, None);
        if let Some(all) = self.room.as_ref().and_then(|p| p.Children().ok()) {
            let mut at = 0;
            if all.IndexOf(&self.host, &mut at).unwrap_or(false) {
                let _ = all.RemoveAt(at);
            }
        }
    }
}
fn white(a: f32) -> Result<SolidColorBrush> {
    SolidColorBrush::CreateInstanceWithColor(Color { A: (a * 255.0) as u8, R: 255, G: 255, B: 255 })
}

/// Ce que chaque fil d'affichage connaît : ces objets ne se touchent que depuis leur fil.
#[derive(Default)]
struct Here {
    window: HWND,
    pieces: HashMap<u64, Rc<Piece>>,
}
thread_local!(static HERE: RefCell<Here> = RefCell::default());

#[implement(IVisualTreeServiceCallback2)]
pub struct Watcher {
    pub tools: IXamlDiagnostics,
}
impl Watcher_Impl {
    fn find(&self, e: &VisualElement) -> Result<DependencyObject> {
        unsafe { self.tools.GetIInspectableFromHandle(e.Handle) }.and_then(|i: IInspectable| i.cast())
    }
    fn seen(&self, _link: &ParentChildRelation, e: &VisualElement, gone: bool) {
        #[cfg(feature = "essai")]
        crate::note(_link, e, gone);
        let Some(kind) = kind(&e.Name) else { return };
        if gone {
            // Lâché hors de l'emprunt : cela peut rappeler cette bibliothèque.
            let _old = HERE.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.pieces.remove(&e.Handle)));
            return;
        }
        window();
        let Ok(what) = self.find(e) else { return };
        let p = Rc::new(Piece { kind, what, was: RefCell::default(), pane: RefCell::default(), on: Cell::new(false) });
        let _old = HERE.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.pieces.insert(e.Handle, p.clone())));
        p.set(ON.load(Relaxed));
    }
}
impl IVisualTreeServiceCallback_Impl for Watcher_Impl {
    fn OnVisualTreeChange(&self, link: &ParentChildRelation, e: &VisualElement, how: VisualMutationType) -> Result<()> {
        if !crate::LEFT.load(Relaxed) {
            self.seen(link, e, how == Remove);
        }
        Ok(())
    }
}
impl IVisualTreeServiceCallback2_Impl for Watcher_Impl {
    fn OnElementStateChanged(&self, _: u64, _: VisualElementState, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
}

/// Le premier réglage, reçu au chargement : allumé ou non, et de quoi surveiller GlassDesk.
pub fn begin(first: &[isize]) {
    ON.store(first.first().is_some_and(|o| *o != 0), Relaxed);
    watch(first.get(1).copied().unwrap_or(0));
}
/// Tous les fils d'affichage l'apprennent, chacun par sa fenêtre.
fn tell_all(msg: u32, w: usize, l: isize) {
    let mut last = None;
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, CLASS, PCWSTR::null()) } {
        if h.0.is_null() {
            break;
        }
        let _ = unsafe { PostMessageW(Some(h), msg, WPARAM(w), LPARAM(l)) };
        last = Some(h);
    }
}
/// Prévient quand ce GlassDesk se ferme. Ce programme vit enfermé, et ne peut pas le chercher lui-même : GlassDesk donne de quoi.
fn watch(owner: isize) {
    unsafe extern "system" fn gone(at: *mut c_void, _: bool) {
        tell_all(GONE, 0, at as isize);
    }
    if owner == 0 || OWNER.swap(owner, Relaxed) == owner {
        return;
    }
    let mut wait = HANDLE::default();
    let _ = unsafe { RegisterWaitForSingleObject(&mut wait, HANDLE(owner as *mut _), Some(gone), Some(owner as *const _), INFINITE, WT_EXECUTEONLYONCE) };
}

/// La fenêtre invisible de ce fil, ouverte la première fois.
fn window() -> HWND {
    let h = HERE.with(|h| h.try_borrow().map(|h| h.window).unwrap_or_default());
    if !h.0.is_null() {
        return h;
    }
    let w = unsafe {
        let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: crate::me(), lpszClassName: CLASS, ..Default::default() };
        RegisterClassW(&class);
        CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(crate::me()), None).unwrap_or_default()
    };
    HERE.with(|h| {
        if let Ok(mut h) = h.try_borrow_mut() {
            h.window = w;
        }
    });
    w
}
/// Habille tous les morceaux de ce fil, ou les rend à Windows.
fn apply() {
    let all: Vec<Rc<Piece>> = HERE.with(|h| h.try_borrow().map(|h| h.pieces.values().cloned().collect()).unwrap_or_default());
    all.iter().for_each(|p| p.set(ON.load(Relaxed)));
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        SET => {
            ON.store(wp.0 != 0, Relaxed);
            watch(lp.0);
            apply();
        }
        // Un GlassDesk plus récent a pu prendre le relais.
        GONE if OWNER.load(Relaxed) == lp.0 => {
            ON.store(false, Relaxed);
            apply();
        }
        GONE => {}
        LEAVE => {
            ON.store(false, Relaxed);
            apply();
            crate::LEFT.store(true, Relaxed);
            let _old = HERE.with(|h| h.try_borrow_mut().map(|mut h| std::mem::take(&mut *h)).ok());
            let _ = DestroyWindow(hwnd);
        }
        #[cfg(feature = "essai")]
        DUMP => dump(),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(1)
}

// ---------------- Essais : de quoi ces panneaux sont faits ----------------

#[cfg(feature = "essai")]
use crate::ilot::{children, class};
#[cfg(feature = "essai")]
fn dump() {
    use std::io::Write;
    // Les racines : tout en haut, au-dessus des morceaux connus.
    let mut tops: Vec<DependencyObject> = vec![];
    for p in HERE.with(|h| h.borrow().pieces.values().cloned().collect::<Vec<_>>()) {
        let mut at = p.what.clone();
        while let Ok(up) = VisualTreeHelper::GetParent(&at) {
            at = up;
        }
        if !tops.contains(&at) {
            tops.push(at);
        }
    }
    let mut t = format!("=== fil {:?}, {} racines\r\n", std::thread::current().id(), tops.len());
    for d in &tops {
        if let Ok(u) = d.cast::<UIElement>() {
            tree(d, &u, 0, &mut t);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open("C:\\Users\\Public\\glassdesk-panneaux.txt") {
        let _ = f.write_all(t.as_bytes());
    }
}
#[cfg(feature = "essai")]
fn tree(e: &DependencyObject, root: &UIElement, depth: usize, out: &mut String) {
    let kind = class(e);
    let mut l = format!("{}{}", " ".repeat(depth), kind.strip_prefix("Windows.UI.Xaml.").unwrap_or(&kind));
    if let Ok(f) = e.cast::<FrameworkElement>() {
        let name = f.Name().map(|n| n.to_string()).unwrap_or_default();
        if !name.is_empty() {
            l += &format!("#{name}");
        }
        let at = f.TransformToVisual(root).and_then(|t| t.TransformPoint(Point { X: 0.0, Y: 0.0 })).unwrap_or_default();
        l += &format!(" {:.0}x{:.0} en {:.0},{:.0}", f.ActualWidth().unwrap_or(0.0), f.ActualHeight().unwrap_or(0.0), at.X, at.Y);
        if let Ok(m) = f.Margin() {
            if m.Left + m.Top + m.Right + m.Bottom != 0.0 {
                l += &format!(" marge {},{},{},{}", m.Left, m.Top, m.Right, m.Bottom);
            }
        }
        l += &format!(" thème {}", f.ActualTheme().map(|t| t.0).unwrap_or(-1));
    }
    if let Ok(u) = e.cast::<UIElement>() {
        if u.Visibility().is_ok_and(|v| v != Visibility::Visible) {
            l += " CACHÉ";
        }
        let o = u.Opacity().unwrap_or(1.0);
        if o != 1.0 {
            l += &format!(" opacité {o:.2}");
        }
        if let Ok(s) = u.Shadow() {
            l += &format!(" ombre {}", s.cast::<IInspectable>().and_then(|i| i.GetRuntimeClassName()).unwrap_or_default());
        }
        if let Ok(t) = u.Translation() {
            if t.Z != 0.0 {
                l += &format!(" z {}", t.Z);
            }
        }
    }
    let round = |r: Result<CornerRadius>| r.map(|r| if r.TopLeft + r.BottomRight > 0.0 { format!(" coins {},{},{},{}", r.TopLeft, r.TopRight, r.BottomRight, r.BottomLeft) } else { String::new() }).unwrap_or_default();
    if let Ok(b) = e.cast::<Border>() {
        l += &format!(" fond {} bord {} {}{}", paint(b.Background()), paint(b.BorderBrush()), b.BorderThickness().map(|t| t.Left).unwrap_or(0.0), round(b.CornerRadius()));
    } else if let Ok(p) = e.cast::<Panel>() {
        l += &format!(" fond {}", paint(p.Background()));
        if let Ok(g) = e.cast::<Grid>() {
            l += &format!(" bord {} {}{}", paint(g.BorderBrush()), g.BorderThickness().map(|t| t.Left).unwrap_or(0.0), round(g.CornerRadius()));
        }
    } else if let Ok(c) = e.cast::<Control>() {
        l += &format!(" fond {} bord {} {}", paint(c.Background()), paint(c.BorderBrush()), c.BorderThickness().map(|t| t.Left).unwrap_or(0.0));
    } else if let Ok(c) = e.cast::<ContentPresenter>() {
        l += &format!(" fond {}{}", paint(c.Background()), round(c.CornerRadius()));
    } else if let Ok(s) = e.cast::<Shape>() {
        l += &format!(" couleur {} trait {}", paint(s.Fill()), paint(s.Stroke()));
    } else if let Ok(t) = e.cast::<TextBlock>() {
        l += &format!(" « {} » {}", t.Text().map(|t| t.to_string().chars().take(30).collect::<String>()).unwrap_or_default(), paint(t.Foreground()));
    }
    *out += &l;
    *out += "\r\n";
    for c in children(e) {
        tree(&c, root, depth + 1, out);
    }
}
#[cfg(feature = "essai")]
fn paint(b: Result<Brush>) -> String {
    let Ok(b) = b else { return "-".into() };
    let kind = b.cast::<IInspectable>().and_then(|i| i.GetRuntimeClassName()).map(|n| n.to_string()).unwrap_or_default();
    let c = |c: Result<Color>| c.map(|c| format!("{:02x}{:02x}{:02x}{:02x}", c.A, c.R, c.G, c.B)).unwrap_or_default();
    let mut t = kind.rsplit('.').next().unwrap_or_default().to_string();
    if let Ok(s) = b.cast::<SolidColorBrush>() {
        t = c(s.Color());
    }
    if let Ok(a) = b.cast::<AcrylicBrush>() {
        t += &format!("({} à {:.2}, secours {}{})", c(a.TintColor()), a.TintOpacity().unwrap_or(0.0), c(a.FallbackColor()), if a.BackgroundSource().is_ok_and(|s| s == AcrylicBackgroundSource::HostBackdrop) { ", bureau" } else { "" });
    }
    let o = b.Opacity().unwrap_or(1.0);
    if o != 1.0 {
        t += &format!(" à {o:.2}");
    }
    t
}

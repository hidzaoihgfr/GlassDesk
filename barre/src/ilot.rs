//! Les bulles de verre de la barre : l'îlot des applications, qui grandit avec elles, à droite les icônes et l'heure, et à
//! gauche la musique. Un halo suit la souris, et les icônes des applications grossissent sous elle.
use crate::groupe::{is_app, span, tray, Item, Node};
use crate::liens::*;
use crate::musique::Music;
use crate::plan::room;
use crate::verre::{blur, Glass, ROUND, TOP};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Instant;
use windows_core::{IInspectable, Interface, Result};

/// Espace autour des icônes, en points.
const SIDE: f32 = 6.0;
/// Ce qui sépare en plus l'heure des icônes de droite.
const APART: f64 = 10.0;
/// De combien grossit l'icône sous la souris, et jusqu'où cela se sent.
const GROW: f32 = 0.42;
const REACH: f32 = 38.0;

/// Ce qui se règle.
#[derive(Clone, Copy, Default, PartialEq)]
pub struct Wish {
    /// Voile sombre, de 0 à 1.
    pub veil: f32,
    pub grow: bool,
    pub side: bool,
    pub music: bool,
}

#[derive(Clone, Copy, Default)]
struct At {
    /// Bords gauche et droit : où ils sont, et où ils vont.
    now: (f32, f32),
    goal: (f32, f32),
    glow: f32,
    glow_goal: f32,
    /// Sa place est connue : elle se montre, en douceur.
    shown: bool,
    seen: f32,
}

/// Rejoint une valeur en ralentissant. `true` : c'est fait.
pub fn to(a: &mut f32, b: f32, dt: f32, speed: f32, near: f32) -> bool {
    *a += (b - *a) * (1.0 - (-dt * speed).exp());
    if (b - *a).abs() < near {
        *a = b;
    }
    *a == b
}

/// Une bulle : un rectangle flou, et le verre dessiné par-dessus.
struct Bubble {
    glass: Glass,
    fill: Rectangle,
    at: Cell<At>,
}

impl Bubble {
    fn new(root: &ContainerVisual, fill: Rectangle) -> Result<Bubble> {
        let glass = Glass::new(&root.Compositor()?)?;
        fill.SetOpacity(0.0)?;
        glass.root.SetOpacity(0.0)?;
        root.Children()?.InsertAtTop(&glass.root)?;
        Ok(Bubble { glass, fill, at: Cell::default() })
    }
    /// Une bulle de plus, à côté du fond de la barre.
    fn extra(root: &ContainerVisual, holder: &Panel) -> Result<Bubble> {
        let r = Rectangle::new()?;
        r.SetFill(&blur(0.05, 40)?)?;
        r.SetIsHitTestVisible(false)?;
        r.SetOpacity(0.0)?;
        holder.Children()?.Append(&r)?;
        Bubble::new(root, r)
    }
    /// Retire une bulle de plus.
    fn leave(&self, holder: &Panel) {
        if let (Ok(all), Ok(e)) = (holder.Children(), self.fill.cast::<UIElement>()) {
            let mut at = 0;
            if all.IndexOf(&e, &mut at).unwrap_or(false) {
                let _ = all.RemoveAt(at);
            }
        }
        if let Ok(all) = self.glass.root.Parent().and_then(|p| p.Children()) {
            let _ = all.Remove(&self.glass.root);
        }
    }

    /// Sa nouvelle place, ou aucune. `true` : quelque chose a changé.
    fn aim(&self, goal: Option<(f32, f32)>) -> bool {
        let mut a = self.at.get();
        let before = a.shown;
        if let Some(g) = goal {
            if before && (a.goal.0 - g.0).abs() < 0.5 && (a.goal.1 - g.1).abs() < 0.5 {
                return false;
            }
            a.goal = g;
            if a.seen == 0.0 {
                a.now = g;
            }
        }
        a.shown = goal.is_some();
        self.at.set(a);
        a.shown || before
    }

    fn follow(&self, x: Option<f32>) {
        let mut a = self.at.get();
        a.glow_goal = if a.shown && x.is_some_and(|x| x > a.now.0 - 40.0 && x < a.now.1 + 40.0) { 1.0 } else { 0.0 };
        self.at.set(a);
    }

    fn step(&self, dt: f32) -> bool {
        let mut a = self.at.get();
        let seen = if a.shown { 1.0 } else { 0.0 };
        let still = [
            to(&mut a.now.0, a.goal.0, dt, 13.0, 0.2),
            to(&mut a.now.1, a.goal.1, dt, 13.0, 0.2),
            to(&mut a.glow, a.glow_goal, dt, 9.0, 0.005),
            to(&mut a.seen, seen, dt, 12.0, 0.01),
        ];
        self.at.set(a);
        still.iter().all(|s| *s)
    }

    fn place(&self, wide: f32, high: f32, mouse: (f32, f32)) {
        let a = self.at.get();
        let _ = self.fill.SetOpacity(a.seen as f64);
        let _ = self.glass.root.SetOpacity(a.seen);
        if a.seen == 0.0 {
            return;
        }
        // Une barre alignée à gauche, ou pleine, touche le bord de l'écran : l'arrondi doit rester visible.
        let (l, r) = (a.now.0.max(TOP), a.now.1.min(wide - TOP));
        let _ = self.fill.SetMargin(Thickness { Left: l as f64, Top: TOP as f64, Right: (wide - r).max(0.0) as f64, Bottom: TOP as f64 });
        let _ = self.fill.SetRadiusX(ROUND as f64);
        let _ = self.fill.SetRadiusY(ROUND as f64);
        let _ = self.glass.place(l, r - l, high - 2.0 * TOP, mouse, a.glow);
    }
}

/// Une icône d'application qui grossit sous la souris.
struct Icon {
    button: DependencyObject,
    what: UIElement,
    scale: ScaleTransform,
    /// Ce qu'elle avait avant.
    was: Option<Transform>,
    origin: Point,
    /// Son milieu, et sa taille du moment.
    middle: Cell<f32>,
    size: Cell<f32>,
}

impl Icon {
    fn new(button: &DependencyObject) -> Option<Icon> {
        let what = below(button, "Icon", 4)?;
        let was = what.RenderTransform().ok();
        // Windows s'en sert déjà pour autre chose : on n'y touche pas.
        if was.as_ref().is_some_and(|t| t.cast::<DependencyObject>().map(|t| class(&t)).as_deref() != Ok("Windows.UI.Xaml.Media.MatrixTransform")) {
            return None;
        }
        let origin = what.RenderTransformOrigin().ok()?;
        let scale = ScaleTransform::new().ok()?;
        what.SetRenderTransformOrigin(Point { X: 0.5, Y: 0.5 }).ok()?;
        what.SetRenderTransform(&scale).ok()?;
        Some(Icon { button: button.clone(), what, scale, was, origin, middle: Cell::new(0.0), size: Cell::new(1.0) })
    }
    fn grow(&self, size: f32) {
        if (size - self.size.get()).abs() > 0.002 || size == 1.0 && self.size.get() != 1.0 {
            self.size.set(size);
            let _ = self.scale.SetScaleX(size as f64);
            let _ = self.scale.SetScaleY(size as f64);
        }
    }
    fn end(&self) {
        let _ = self.what.SetRenderTransform(self.was.as_ref());
        let _ = self.what.SetRenderTransformOrigin(self.origin);
    }
}

/// À gauche, la musique : sa bulle, et ce qu'elle contient.
struct Tune {
    holder: Panel,
    bubble: Bubble,
    music: Rc<Music>,
}

impl Tune {
    fn new(key: u64, frame: &FrameworkElement, holder: &Panel, root: &ContainerVisual) -> Result<Tune> {
        let grid: Panel = below(&frame.cast()?, "RootGrid", 1).ok_or_else(missing)?.cast()?;
        let bubble = Bubble::extra(root, holder)?;
        match Music::new(key, &grid) {
            Ok(m) => Ok(Tune { holder: holder.clone(), bubble, music: Rc::new(m) }),
            Err(e) => {
                bubble.leave(holder);
                Err(e)
            }
        }
    }
    fn end(&self) {
        self.music.end();
        self.bubble.leave(&self.holder);
    }
}
fn missing() -> windows_core::Error {
    windows_core::HRESULT(-1).into()
}

/// La droite de la barre : une bulle pour les icônes, une autre pour l'heure.
struct Right {
    tray: UIElement,
    /// L'heure, un peu écartée des icônes pour laisser la place aux deux bords, et la marge qu'elle avait.
    clock: Option<(FrameworkElement, Thickness)>,
    holder: Panel,
    bubbles: [Bubble; 2],
    moved: i64,
    left: i64,
}

#[derive(Clone, Copy)]
struct Moving {
    mouse: (f32, f32),
    goal: (f32, f32),
    last: Instant,
    /// Le dessin est en train de suivre un mouvement.
    beat: Option<i64>,
    /// La taille de la barre au dernier dessin.
    size: (f32, f32),
}

pub struct Island {
    /// Numéro du fond de barre auquel il appartient.
    key: u64,
    back: UIElement,
    frame: FrameworkElement,
    root: ContainerVisual,
    apps: Bubble,
    /// Ce que le fond avait avant : marges et arrondis.
    was: (Thickness, f64, f64),
    list: RefCell<Option<UIElement>>,
    icons: RefCell<Vec<Rc<Icon>>>,
    right: RefCell<Option<Rc<Right>>>,
    tune: RefCell<Option<Rc<Tune>>>,
    /// Ce que Windows range à droite.
    tray: RefCell<Vec<Rc<Part>>>,
    wish: Cell<Wish>,
    /// Dernière fois que la droite a été cherchée.
    tried: Cell<Instant>,
    door: Option<Door>,
    moving: Cell<Moving>,
    layout: i64,
    moved: i64,
    left: i64,
}

pub(crate) fn class(e: &DependencyObject) -> String {
    e.cast::<IInspectable>().and_then(|i| i.GetRuntimeClassName()).map(|n| n.to_string()).unwrap_or_default()
}
/// Le premier parent de ce genre.
pub(crate) fn above(e: &UIElement, kind: &str) -> Result<UIElement> {
    let mut at: DependencyObject = e.cast()?;
    loop {
        at = VisualTreeHelper::GetParent(&at)?;
        if class(&at) == kind {
            return at.cast();
        }
    }
}
/// Le premier bouton visible à l'intérieur.
fn button_in(e: &DependencyObject, depth: u32) -> Option<DependencyObject> {
    for i in 0..VisualTreeHelper::GetChildrenCount(e).ok()? {
        let c = VisualTreeHelper::GetChild(e, i).ok()?;
        if c.cast::<UIElement>().and_then(|u| u.Visibility()) != Ok(Visibility::Visible) {
            continue;
        }
        if class(&c).ends_with("Button") {
            return Some(c);
        }
        if let Some(b) = depth.checked_sub(1).and_then(|d| button_in(&c, d)) {
            return Some(b);
        }
    }
    None
}
/// Le premier descendant qui porte ce nom.
fn below(e: &DependencyObject, name: &str, depth: u32) -> Option<UIElement> {
    for i in 0..VisualTreeHelper::GetChildrenCount(e).ok()? {
        let c = VisualTreeHelper::GetChild(e, i).ok()?;
        if c.cast::<FrameworkElement>().and_then(|f| f.Name()).is_ok_and(|n| n == name) {
            return c.cast().ok();
        }
        if depth > 0 {
            if let Some(f) = below(&c, name, depth - 1) {
                return Some(f);
            }
        }
    }
    None
}

/// Sa place dans la barre, s'il est visible. Une place gardée pour plus tard attend loin de l'écran.
fn place_of(c: &DependencyObject, back: &UIElement, wide: f32) -> Option<Item> {
    let e = c.cast::<UIElement>().ok()?;
    let w = c.cast::<FrameworkElement>().and_then(|f| f.ActualWidth()).unwrap_or(0.0) as f32;
    if w < 4.0 || e.Visibility() != Ok(Visibility::Visible) {
        return None;
    }
    let p = e.TransformToVisual(back).and_then(|t| t.TransformPoint(Point { X: 0.0, Y: 0.0 })).ok()?;
    (p.X >= -1.0 && p.X + w <= wide + 1.0).then(|| Item { kind: class(c), left: p.X, right: p.X + w })
}
fn children(e: &DependencyObject) -> Vec<DependencyObject> {
    (0..VisualTreeHelper::GetChildrenCount(e).unwrap_or(0)).filter_map(|i| VisualTreeHelper::GetChild(e, i).ok()).collect()
}

/// Un morceau de la droite de la barre : l'heure, ou des icônes.
struct Part {
    what: DependencyObject,
    name: String,
    clock: bool,
}

impl Node for DependencyObject {
    fn kind(&self) -> String {
        class(self)
    }
    fn name(&self) -> String {
        self.cast::<FrameworkElement>().and_then(|f| f.Name()).map(|n| n.to_string()).unwrap_or_default()
    }
    fn inside(&self) -> Vec<DependencyObject> {
        children(self)
    }
}
/// Le tout premier parent.
fn top(e: &DependencyObject) -> DependencyObject {
    let mut at = e.clone();
    while let Ok(p) = VisualTreeHelper::GetParent(&at) {
        at = p;
    }
    at
}

/// Ce que Windows range dans la barre, écrit à côté des réglages : de quoi comprendre une bulle mal placée. Une fois sans
/// rien à droite, avec tout ce que contient la barre, puis une fois complet.
fn note(top: &DependencyObject, back: &UIElement, apps: &[Item], right: &[(Rc<Part>, Item)], wide: f32) {
    static DONE: AtomicU8 = AtomicU8::new(0);
    let now = if right.is_empty() { 1 } else { 2 };
    if DONE.fetch_max(now, Ordering::Relaxed) >= now {
        return;
    }
    let Some(d) = std::env::var_os("LOCALAPPDATA") else { return };
    let mut t = format!("barre de {wide:.0} points\r\n");
    for i in apps {
        t += &format!("{} {:.0}-{:.0} {}\r\n", if is_app(i) { "+" } else { "-" }, i.left, i.right, i.kind);
    }
    for (p, i) in right {
        t += &format!("> {:.0}-{:.0} {} #{}{}\r\n", i.left, i.right, i.kind, p.name, if p.clock { " (heure)" } else { "" });
    }
    if right.is_empty() {
        t += "rien trouvé à droite, voici toute la barre\r\n";
        outline(top, back, 0, &mut t);
    }
    let _ = std::fs::write(std::path::Path::new(&d).join("GlassDesk").join("barre.txt"), t);
}
/// Le genre, le nom et la place de chaque élément. Aucun texte affiché n'est lu.
fn outline(e: &DependencyObject, back: &UIElement, depth: usize, t: &mut String) {
    for c in children(e) {
        if t.len() > 60_000 || depth > 24 {
            return;
        }
        let at = c.cast::<UIElement>().and_then(|e| e.TransformToVisual(back)?.TransformPoint(Point { X: 0.0, Y: 0.0 })).map(|p| p.X).unwrap_or(-1.0);
        let w = c.cast::<FrameworkElement>().and_then(|f| f.ActualWidth()).unwrap_or(-1.0);
        *t += &format!("{}{} #{} {at:.0}+{w:.0}\r\n", " ".repeat(depth), c.kind(), c.name());
        outline(&c, back, depth + 1, t);
    }
}

impl Right {
    fn new(key: u64, parts: &[Rc<Part>], holder: &Panel, root: &ContainerVisual) -> Result<Right> {
        let tray: UIElement = VisualTreeHelper::GetParent(&parts.first().ok_or_else(missing)?.what)?.cast()?;
        let bubbles = [Bubble::extra(root, holder)?, Bubble::extra(root, holder)?];
        let (moved, left) = pointer(key, &tray)?;
        // Un deuxième écran n'a que l'heure : elle n'a personne dont s'écarter.
        let clock = parts.iter().find(|p| p.clock && p.name != "SecondaryClockStack").and_then(|p| {
            let c: FrameworkElement = p.what.cast().ok()?;
            let was = c.Margin().ok()?;
            c.SetMargin(Thickness { Left: was.Left + APART, ..was }).ok()?;
            Some((c, was))
        });
        Ok(Right { tray, clock, holder: holder.clone(), bubbles, moved, left })
    }

    fn aim(&self, items: &[(Rc<Part>, Item)]) -> bool {
        let mut at: [Option<(f32, f32)>; 2] = [None; 2];
        for (p, i) in items {
            let a = &mut at[p.clock as usize];
            *a = Some(a.map_or((i.left, i.right), |(l, r)| (l.min(i.left), r.max(i.right))));
        }
        // Si l'heure n'a pas pu s'écarter, les deux bulles se partagent le peu de place qu'il y a.
        let apart = at[0].zip(at[1]).is_none_or(|(i, c)| c.0 - i.1 > APART as f32 - 2.0);
        let (end, start) = if apart { (3.0, -1.0) } else { (-2.0, 2.5) };
        let icons = self.bubbles[0].aim(at[0].map(|(l, r)| (l - 3.0, r + end)));
        let clock = self.bubbles[1].aim(at[1].map(|(l, r)| (l + start, r + 3.0)));
        icons || clock
    }

    fn end(&self) {
        if let Some((c, was)) = &self.clock {
            let _ = c.SetMargin(*was);
        }
        let _ = self.tray.RemovePointerMoved(self.moved);
        let _ = self.tray.RemovePointerExited(self.left);
        self.bubbles.iter().for_each(|b| b.leave(&self.holder));
    }
}

/// Ces rappels ne gardent que le numéro : l'îlot est retrouvé à chaque fois, s'il existe encore.
fn pointer(key: u64, on: &UIElement) -> Result<(i64, i64)> {
    let moved = on.PointerMoved(&PointerEventHandler::new(move |_, e| {
        if let Some(e) = e.as_ref() {
            crate::with_island(key, |i| drop(i.follow(e)));
        }
        Ok(())
    }))?;
    let left = on.PointerExited(&PointerEventHandler::new(move |_, _| {
        crate::with_island(key, |i| i.dim());
        Ok(())
    }))?;
    Ok((moved, left))
}

/// Essais : range la droite de la barre à l'intérieur du cadre des applications, comme le font les Windows récents.
#[cfg(feature = "recente")]
fn like_recent(frame: &FrameworkElement) -> Result<()> {
    let all = VisualTreeHelper::GetParent(&frame.cast::<DependencyObject>()?)?;
    let Some(side) = children(&all).into_iter().find(|c| class(c) == "SystemTray.SystemTrayFrame") else { return Ok(()) };
    let (side, from): (UIElement, _) = (side.cast()?, all.cast::<Panel>()?.Children()?);
    let mut at = 0;
    if from.IndexOf(&side, &mut at)? {
        from.RemoveAt(at)?;
    }
    let (room, grid): (_, Panel) = (Border::new()?, below(&frame.cast()?, "RootGrid", 1).ok_or_else(missing)?.cast()?);
    room.SetChild(&side)?;
    room.SetHorizontalAlignment(HorizontalAlignment::Right)?;
    Grid::SetColumnSpan(&room, 16)?;
    Grid::SetRowSpan(&room, 16)?;
    grid.Children()?.Append(&room)
}

/// Un calque transparent par-dessus le bouton Démarrer : lui seul reçoit les clics.
struct Door {
    on: Panel,
    all: Canvas,
    right: Rc<Cell<bool>>,
}
impl Door {
    fn new(frame: &FrameworkElement) -> Result<Door> {
        let on: Panel = below(&frame.cast()?, "RootGrid", 1).ok_or_else(missing)?.cast()?;
        let all = Canvas::new()?;
        all.SetBackground(&SolidColorBrush::CreateInstanceWithColor(Color { A: 0, R: 255, G: 255, B: 255 })?)?;
        all.SetHorizontalAlignment(HorizontalAlignment::Left)?;
        let e: UIElement = all.cast()?;
        let right = Rc::new(Cell::new(false));
        thread_local!(static RIGHT: Cell<bool> = const { Cell::new(false) });
        e.PointerPressed(&PointerEventHandler::new(move |s, e| {
            if let (Some(s), Some(e)) = (s.as_ref(), e.as_ref()) {
                let p = e.GetCurrentPoint(&s.cast::<UIElement>()?)?.Properties()?;
                RIGHT.set(p.IsRightButtonPressed()?);
                e.SetHandled(true)?;
            }
            Ok(())
        }))?;
        e.PointerReleased(&PointerEventHandler::new(move |_, e| {
            if let Some(e) = e.as_ref() {
                e.SetHandled(true)?;
            }
            unsafe {
                if let Ok(h) = FindWindowW(windows_core::w!("SondeMenu"), windows_core::PCWSTR::null()) {
                    let _ = AllowSetForegroundWindow(crate::state().owner);
                    let _ = PostMessageW(Some(h), WM_APP + 9, WPARAM(if RIGHT.get() { 2 } else { 1 }), LPARAM(0));
                }
            }
            Ok(())
        }))?;
        e.RightTapped(&RightTappedEventHandler::new(|_, e| e.as_ref().map_or(Ok(()), |e| e.SetHandled(true))))?;
        e.ContextRequested(&TypedEventHandler::<UIElement, ContextRequestedEventArgs>::new(|_, e| e.as_ref().map_or(Ok(()), |e| e.SetHandled(true))))?;
        let f: FrameworkElement = all.cast()?;
        Grid::SetColumnSpan(&f, 16)?;
        Grid::SetRowSpan(&f, 16)?;
        on.Children()?.Append(&e)?;
        Ok(Door { on, all, right })
    }
    fn place(&self, left: f32, right: f32) {
        self.right.set(true);
        let _ = self.all.SetMargin(Thickness { Left: left as f64, Top: 0.0, Right: 0.0, Bottom: 0.0 });
        let _ = self.all.SetWidth((right - left) as f64);
    }
    fn end(&self) {
        let mut at = 0;
        if let (Ok(all), Ok(e)) = (self.on.Children(), self.all.cast::<UIElement>()) {
            if all.IndexOf(&e, &mut at).unwrap_or(false) {
                let _ = all.RemoveAt(at);
            }
        }
    }
}

impl Island {
    pub fn new(key: u64, fill: &UIElement) -> Result<Island> {
        let rect: Rectangle = fill.cast()?;
        let back = above(fill, "Taskbar.TaskbarBackground")?;
        let frame: FrameworkElement = above(&back, "Taskbar.TaskbarFrame")?.cast()?;
        #[cfg(feature = "recente")]
        let _ = like_recent(&frame);
        let was = (rect.Margin()?, rect.RadiusX()?, rect.RadiusY()?);
        let root = ElementCompositionPreview::GetElementVisual(&back)?.Compositor()?.CreateContainerVisual()?;
        ElementCompositionPreview::SetElementChildVisual(&back, &root)?;
        let apps = Bubble::new(&root, rect)?;
        let frame_ = frame.clone();
        let layout = frame.LayoutUpdated(&EventHandler::<IInspectable>::new(move |_, _| {
            crate::with_island(key, |i| i.measure());
            Ok(())
        }))?;
        let (moved, left) = pointer(key, &frame.cast()?)?;
        let moving = Moving { mouse: (0.0, 0.0), goal: (0.0, 0.0), last: Instant::now(), beat: None, size: (0.0, 0.0) };
        Ok(Island {
            key,
            back,
            frame,
            root,
            apps,
            was,
            list: RefCell::new(None),
            icons: RefCell::default(),
            right: RefCell::new(None),
            tune: RefCell::new(None),
            tray: RefCell::default(),
            wish: Cell::default(),
            tried: Cell::new(Instant::now()),
            door: Door::new(&frame_).ok(),
            moving: Cell::new(moving),
            layout,
            moved,
            left,
        })
    }

    pub fn set(&self, w: Wish) {
        self.wish.set(w);
        self.tried.set(Instant::now());
        let holder = || -> Result<Panel> { VisualTreeHelper::GetParent(&self.apps.fill.cast::<DependencyObject>()?)?.cast() };
        let (right, tune) = (self.right(), self.tune());
        // Windows reconstruit parfois toute cette partie : les bulles changent alors avec elle.
        let moved = self.look_right();
        if w.side != right.is_some() || moved && right.is_some() {
            right.iter().for_each(|r| r.end());
            let new = w.side.then(|| Right::new(self.key, &self.parts(), &holder().ok()?, &self.root).ok().map(Rc::new)).flatten();
            let _old = self.right.try_borrow_mut().map(|mut r| std::mem::replace(&mut *r, new));
        }
        if w.music != tune.is_some() {
            tune.iter().for_each(|t| t.end());
            let new = w.music.then(|| Tune::new(self.key, &self.frame, &holder().ok()?, &self.root).ok().map(Rc::new)).flatten();
            let _old = self.tune.try_borrow_mut().map(|mut t| std::mem::replace(&mut *t, new));
        }
        self.each(|b| b.glass.shade(w.veil));
        if !w.grow {
            self.keep_icons(vec![]);
        }
        self.measure();
    }

    /// Un autre morceau, ou un autre état.
    pub fn sing(&self) {
        if let Some(t) = self.tune() {
            t.music.read();
            self.measure();
            self.run();
        }
    }

    /// Rend à la barre de Windows tout ce qui a été changé.
    pub fn end(&self) {
        self.rest();
        let _ = self.frame.RemoveLayoutUpdated(self.layout);
        if let Ok(p) = self.frame.cast::<UIElement>() {
            let _ = p.RemovePointerMoved(self.moved);
            let _ = p.RemovePointerExited(self.left);
        }
        self.keep_icons(vec![]);
        if let Some(r) = self.right() {
            r.end();
        }
        if let Some(t) = self.tune() {
            t.end();
        }
        if let Some(d) = &self.door {
            d.end();
        }
        let _ = ElementCompositionPreview::SetElementChildVisual(&self.back, None::<&Visual>);
        let _ = self.apps.fill.SetMargin(self.was.0);
        let _ = self.apps.fill.SetRadiusX(self.was.1);
        let _ = self.apps.fill.SetRadiusY(self.was.2);
    }

    fn right(&self) -> Option<Rc<Right>> {
        self.right.try_borrow().ok().and_then(|r| r.clone())
    }
    fn tune(&self) -> Option<Rc<Tune>> {
        self.tune.try_borrow().ok().and_then(|t| t.clone())
    }
    pub fn music(&self) -> Option<Rc<Music>> {
        self.tune().map(|t| t.music.clone())
    }
    /// Passe en revue toutes les bulles.
    fn each(&self, mut f: impl FnMut(&Bubble)) {
        f(&self.apps);
        self.right().iter().for_each(|r| r.bubbles.iter().for_each(&mut f));
        self.tune().iter().for_each(|t| f(&t.bubble));
    }
    fn parts(&self) -> Vec<Rc<Part>> {
        self.tray.try_borrow().map(|t| t.clone()).unwrap_or_default()
    }
    /// Cherche ce que Windows range à droite. `true` : ce n'est plus la même chose.
    fn look_right(&self) -> bool {
        let new: Vec<Part> = self.frame.cast().map(|f| tray(top(&f))).unwrap_or_default().into_iter().map(|(what, name, clock)| Part { what, name, clock }).collect();
        let old = self.parts();
        if new.len() == old.len() && new.iter().zip(&old).all(|(a, b)| a.what == b.what && a.clock == b.clock) {
            return false;
        }
        if let Ok(mut t) = self.tray.try_borrow_mut() {
            *t = new.into_iter().map(Rc::new).collect();
        }
        true
    }
    /// Ce qui s'y voit, et sa place.
    fn side(&self, wide: f32) -> Vec<(Rc<Part>, Item)> {
        self.parts().into_iter().filter_map(|p| place_of(&p.what, &self.back, wide).map(|i| (p, i))).collect()
    }
    fn list(&self) -> Option<DependencyObject> {
        let known = self.list.try_borrow().ok().and_then(|i| i.clone());
        let i = match known {
            Some(i) => i,
            None => below(&self.frame.cast().ok()?, "TaskbarFrameRepeater", 2)?,
        };
        if let Ok(mut s) = self.list.try_borrow_mut() {
            *s = Some(i.clone());
        }
        i.cast().ok()
    }
    fn size(&self) -> Option<(f32, f32)> {
        self.back.cast::<FrameworkElement>().and_then(|f| Ok((f.ActualWidth()? as f32, f.ActualHeight()? as f32))).ok()
    }

    /// Remplace les icônes suivies. Celles qui n'en sont plus retrouvent leur taille.
    fn keep_icons(&self, new: Vec<Rc<Icon>>) {
        let old = self.icons.try_borrow_mut().map(|mut i| std::mem::replace(&mut *i, new.clone())).unwrap_or_default();
        old.iter().filter(|o| !new.iter().any(|n| Rc::ptr_eq(n, o))).for_each(|o| o.end());
    }

    /// Les applications, l'heure ou les icônes ont-elles bougé ?
    pub fn measure(&self) {
        let (Some(list), Some((wide, high))) = (self.list(), self.size()) else { return };
        // Au démarrage de Windows, la droite de la barre se construit après le reste.
        if self.wish.get().side && self.right().is_none() && self.tried.get().elapsed().as_millis() > 400 {
            return self.set(self.wish.get());
        }
        let mut found: Vec<(DependencyObject, Item)> = vec![];
        for c in children(&list) {
            let Some(item) = place_of(&c, &self.back, wide) else { continue };
            // La recherche se cache dans un élément qui reste là même quand elle est masquée : c'est son bouton qui compte.
            if !item.kind.ends_with("Button") {
                found.extend(button_in(&c, 6).and_then(|b| place_of(&b, &self.back, wide).map(|i| (b, i))));
            }
            found.push((c, item));
        }
        let (buttons, items): (Vec<_>, Vec<_>) = found.into_iter().unzip();
        let around = span(&items);
        if let (Some(d), Some(i)) = (&self.door, items.iter().filter(|i| i.kind == "Taskbar.ExperienceToggleButton").min_by(|a, b| a.left.total_cmp(&b.left))) {
            d.place(i.left, i.right);
        }
        let (right, tune) = (self.right(), self.tune());
        let side = if right.is_some() || tune.is_some() { self.side(wide) } else { vec![] };
        if let (true, Ok(f)) = (around.is_some() && self.wish.get().side, self.frame.cast()) {
            note(&top(&f), &self.back, &items, &side, wide);
        }
        // Un autre écran, ou un autre zoom : tout est à redessiner, même ce qui n'a pas changé de place.
        let mut moved = self.moving.get().size != (wide, high);
        moved |= around.is_some_and(|(l, r)| self.apps.aim(Some((l - SIDE, r + SIDE))));
        moved |= right.is_some_and(|r| r.aim(&side));
        if let Some(t) = tune {
            let from = side.iter().map(|(_, i)| i.left).fold(wide, f32::min);
            let at = around.zip(t.music.wants()).and_then(|((l, r), w)| room(&items, (l - SIDE, r + SIDE), from, &w).map(|(x, n)| (x, x + w[n], n)));
            if let Some((.., n)) = at {
                t.music.arrange(n, high - 2.0 * TOP);
            }
            moved |= t.bubble.aim(at.map(|(l, r, _)| (l, r)));
        }
        if let (true, Some((l, r))) = (self.wish.get().grow, around) {
            let known = self.icons.try_borrow().map(|i| i.clone()).unwrap_or_default();
            let mut icons = vec![];
            for (b, i) in buttons.iter().zip(&items).filter(|(_, i)| is_app(i) && i.left >= l && i.right <= r) {
                let Some(icon) = known.iter().find(|k| k.button == *b).cloned().or_else(|| Icon::new(b).map(Rc::new)) else { continue };
                icon.middle.set((i.left + i.right) / 2.0);
                icons.push(icon);
            }
            if icons.len() != known.len() || !icons.iter().zip(&known).all(|(a, b)| Rc::ptr_eq(a, b)) {
                self.keep_icons(icons);
            }
        }
        if moved {
            self.place();
            self.run();
        }
    }

    fn follow(&self, e: &PointerRoutedEventArgs) -> Result<()> {
        let p = e.GetCurrentPoint(&self.back)?.Position()?;
        let mut m = self.moving.get();
        m.goal = (p.X, p.Y);
        let mut dark = true;
        self.each(|b| dark &= b.at.get().glow < 0.02);
        if dark {
            m.mouse = m.goal;
        }
        self.moving.set(m);
        self.light(Some(p.X));
        Ok(())
    }
    fn dim(&self) {
        self.light(None);
    }
    fn light(&self, x: Option<f32>) {
        self.each(|b| b.follow(x));
        self.run();
    }

    fn place(&self) {
        let Some((wide, high)) = self.size() else { return };
        let mut m = self.moving.get();
        m.size = (wide, high);
        self.moving.set(m);
        let mouse = m.mouse;
        self.each(|b| b.place(wide, high, mouse));
        if let Some(t) = self.tune() {
            let a = t.bubble.at.get();
            t.music.place(a.now.0.max(TOP), a.now.1 - a.now.0.max(TOP), a.seen);
        }
        let glow = self.apps.at.get().glow;
        for i in self.icons.try_borrow().map(|i| i.clone()).unwrap_or_default() {
            let far = (i.middle.get() - mouse.0) / REACH;
            i.grow(if glow == 0.0 { 1.0 } else { 1.0 + GROW * glow * (-far * far).exp() });
        }
    }

    /// Le morceau avance : un tout petit pas, sans réveiller le dessin image par image.
    pub fn beat(&self) {
        let Some(t) = self.tune().filter(|t| t.bubble.at.get().seen > 0.0 && self.moving.get().beat.is_none()) else { return };
        let still = t.music.step(0.05);
        let a = t.bubble.at.get();
        t.music.place(a.now.0.max(TOP), a.now.1 - a.now.0.max(TOP), a.seen);
        if !still {
            self.run();
        }
    }

    /// Suit le mouvement image par image, seulement pendant qu'il dure.
    pub fn run(&self) {
        let mut m = self.moving.get();
        if m.beat.is_some() {
            return;
        }
        let key = self.key;
        m.last = Instant::now();
        m.beat = CompositionTarget::Rendering(&EventHandler::<IInspectable>::new(move |_, _| {
            crate::with_island(key, |i| i.tick());
            Ok(())
        }))
        .ok();
        self.moving.set(m);
        if m.beat.is_none() {
            // Sans rythme, autant aller droit au but.
            self.step(10.0);
            self.place();
        }
    }
    fn rest(&self) {
        let mut m = self.moving.get();
        if let Some(b) = m.beat.take() {
            let _ = CompositionTarget::RemoveRendering(b);
        }
        self.moving.set(m);
    }

    /// Avance de `dt` secondes. `true` : plus rien ne bouge.
    fn step(&self, dt: f32) -> bool {
        let mut m = self.moving.get();
        let mouse = [to(&mut m.mouse.0, m.goal.0, dt, 24.0, 0.3), to(&mut m.mouse.1, m.goal.1, dt, 24.0, 0.3)];
        self.moving.set(m);
        let mut still = mouse.iter().all(|s| *s);
        if let Some(t) = self.tune() {
            // Encore invisible : tout prend sa place d'un coup.
            still &= t.music.step(if t.bubble.at.get().seen == 0.0 { 1000.0 } else { dt });
        }
        self.each(|b| still &= b.step(dt));
        still
    }
    fn tick(&self) {
        let mut m = self.moving.get();
        let now = Instant::now();
        let dt = now.duration_since(std::mem::replace(&mut m.last, now)).as_secs_f32().min(0.05);
        self.moving.set(m);
        let still = self.step(dt);
        if self.music().is_some_and(|m| m.has_changed()) {
            self.measure();
        }
        self.place();
        if still {
            self.rest();
        }
    }
}

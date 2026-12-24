//! L'îlot : une barre en verre qui flotte, comme celle de Pulse. Elle entoure seulement les applications, et grandit
//! avec elles. Un halo suit la souris.
use crate::groupe::{is_app, span, Item};
use crate::liens::*;
use std::cell::{Cell, RefCell};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;
use windows_core::{IInspectable, Interface, Result};
use windows_numerics::Vector2;

/// Espace autour des icônes, et arrondi, en points.
const SIDE: f32 = 6.0;
const TOP: f32 = 2.0;
const ROUND: f32 = 14.0;

#[derive(Clone, Copy)]
struct Motion {
    /// Bords gauche et droit : où ils sont, et où ils vont.
    now: (f32, f32),
    goal: (f32, f32),
    mouse: (f32, f32),
    mouse_goal: (f32, f32),
    glow: f32,
    glow_goal: f32,
    known: bool,
    last: Instant,
    /// Le dessin est en train de suivre un mouvement.
    beat: Option<i64>,
}

/// Le verre lui-même, dessiné sous les icônes par le compositeur de Windows.
struct Glass {
    root: ContainerVisual,
    body: ShapeVisual,
    halo: ShapeVisual,
    /// Forme pleine, et forme du liseré.
    full: CompositionRoundedRectangleGeometry,
    line: CompositionRoundedRectangleGeometry,
    tint: CompositionColorGradientStop,
    tint_low: CompositionColorGradientStop,
    light: CompositionRadialGradientBrush,
    edge: CompositionRadialGradientBrush,
}

fn color(a: f32, v: u8) -> Color {
    Color { A: (a.clamp(0.0, 1.0) * 255.0) as u8, R: v, G: v, B: v }
}
fn vec2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

impl Glass {
    fn new(on: &UIElement) -> Result<Glass> {
        let c = ElementCompositionPreview::GetElementVisual(on)?.Compositor()?;
        let (full, line) = (c.CreateRoundedRectangleGeometry()?, c.CreateRoundedRectangleGeometry()?);
        full.SetCornerRadius(vec2(ROUND, ROUND))?;
        line.SetCornerRadius(vec2(ROUND - 0.5, ROUND - 0.5))?;
        line.SetOffset(vec2(0.5, 0.5))?;
        let slope = |stops: &[(f32, Color)]| -> Result<(CompositionLinearGradientBrush, Vec<CompositionColorGradientStop>)> {
            let b = c.CreateLinearGradientBrush()?;
            b.SetStartPoint(vec2(0.0, 0.0))?;
            b.SetEndPoint(vec2(0.18, 1.0))?;
            let mut v = vec![];
            for (at, col) in stops {
                let s = c.CreateColorGradientStopWithOffsetAndColor(*at, *col)?;
                b.ColorStops()?.Append(&s)?;
                v.push(s);
            }
            Ok((b, v))
        };
        let round = |rx: f32, ry: f32, stops: &[(f32, Color)]| -> Result<CompositionRadialGradientBrush> {
            let b = c.CreateRadialGradientBrush()?;
            b.SetMappingMode(CompositionMappingMode::Absolute)?;
            b.SetEllipseRadius(vec2(rx, ry))?;
            for (at, col) in stops {
                b.ColorStops()?.Append(&c.CreateColorGradientStopWithOffsetAndColor(*at, *col)?)?;
            }
            Ok(b)
        };
        let fill = |v: &ShapeVisual, b: &CompositionBrush| -> Result<()> {
            let s = c.CreateSpriteShapeWithGeometry(&full)?;
            s.SetFillBrush(b)?;
            v.Shapes()?.Append(&s)
        };
        let stroke = |v: &ShapeVisual, b: &CompositionBrush, w: f32| -> Result<()> {
            let s = c.CreateSpriteShapeWithGeometry(&line)?;
            s.SetStrokeBrush(b)?;
            s.SetStrokeThickness(w)?;
            v.Shapes()?.Append(&s)
        };
        let (body, halo) = (c.CreateShapeVisual()?, c.CreateShapeVisual()?);
        // Toujours sombre : une teinte noire, puis la lumière qui vient d'en haut à gauche.
        let (tint, stops) = slope(&[(0.0, color(0.34, 12)), (1.0, color(0.46, 6))])?;
        fill(&body, &tint.cast()?)?;
        fill(&body, &slope(&[(0.0, color(0.17, 255)), (0.55, color(0.055, 255)), (1.0, color(0.075, 255))])?.0.cast()?)?;
        stroke(&body, &slope(&[(0.0, color(0.46, 255)), (0.45, color(0.10, 255)), (1.0, color(0.24, 255))])?.0.cast()?, 1.0)?;
        // Le halo et le liseré éclairé, là où passe la souris.
        let light = round(130.0, 80.0, &[(0.0, color(0.36, 255)), (0.42, color(0.12, 255)), (1.0, color(0.0, 255))])?;
        let edge = round(110.0, 90.0, &[(0.0, color(0.95, 255)), (0.35, color(0.45, 255)), (1.0, color(0.0, 255))])?;
        fill(&halo, &light.cast()?)?;
        stroke(&halo, &edge.cast()?, 1.4)?;
        halo.SetOpacity(0.0)?;
        let root = c.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&body)?;
        root.Children()?.InsertAtTop(&halo)?;
        ElementCompositionPreview::SetElementChildVisual(on, &root)?;
        let mut stops = stops.into_iter();
        let missing = || windows_core::Error::from(windows_core::HRESULT(-1));
        Ok(Glass { root, body, halo, full, line, tint: stops.next().ok_or_else(missing)?, tint_low: stops.next().ok_or_else(missing)?, light, edge })
    }

    fn place(&self, left: f32, width: f32, height: f32) -> Result<()> {
        let size = vec2(width.max(1.0), height.max(1.0));
        self.root.SetOffset(windows_numerics::Vector3 { X: left, Y: TOP, Z: 0.0 })?;
        for v in [&self.body, &self.halo] {
            v.SetSize(size)?;
        }
        self.full.SetSize(size)?;
        self.line.SetSize(vec2((size.X - 1.0).max(1.0), (size.Y - 1.0).max(1.0)))
    }
}

pub struct Island {
    /// Numéro du fond de barre auquel il appartient.
    key: u64,
    fill: Rectangle,
    back: UIElement,
    frame: FrameworkElement,
    icons: RefCell<Option<UIElement>>,
    glass: Glass,
    motion: Cell<Motion>,
    /// Ce que le fond avait avant : marges et arrondis.
    was: (Thickness, f64, f64),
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

/// Si Windows a rangé autre chose avec les applications, il l'écrit une fois à côté des réglages : de quoi comprendre un îlot mal placé.
fn note(items: &[Item], wide: f32) {
    static DONE: AtomicBool = AtomicBool::new(false);
    if items.iter().all(is_app) || DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let Some(d) = std::env::var_os("LOCALAPPDATA") else { return };
    let mut t = format!("barre de {wide:.0} points\r\n");
    for i in items {
        t += &format!("{} {:.0}-{:.0} {}\r\n", if is_app(i) { "+" } else { "-" }, i.left, i.right, i.kind);
    }
    let _ = std::fs::write(std::path::Path::new(&d).join("GlassDesk").join("barre.txt"), t);
}

impl Island {
    pub fn new(key: u64, fill: &UIElement) -> Result<Island> {
        let rect: Rectangle = fill.cast()?;
        let back = above(fill, "Taskbar.TaskbarBackground")?;
        let frame: FrameworkElement = above(&back, "Taskbar.TaskbarFrame")?.cast()?;
        let was = (rect.Margin()?, rect.RadiusX()?, rect.RadiusY()?);
        let glass = Glass::new(&back)?;
        fill.SetOpacity(0.0)?;
        // Ces rappels ne gardent que le numéro : l'îlot est retrouvé à chaque fois, s'il existe encore.
        let layout = frame.LayoutUpdated(&EventHandler::<IInspectable>::new(move |_, _| {
            crate::with_island(key, |i| i.measure());
            Ok(())
        }))?;
        let pointer: UIElement = frame.cast()?;
        let moved = pointer.PointerMoved(&PointerEventHandler::new(move |_, e| {
            if let Some(e) = e.as_ref() {
                crate::with_island(key, |i| drop(i.follow(e)));
            }
            Ok(())
        }))?;
        let left = pointer.PointerExited(&PointerEventHandler::new(move |_, _| {
            crate::with_island(key, |i| i.dim());
            Ok(())
        }))?;
        let motion = Motion { now: (0.0, 0.0), goal: (0.0, 0.0), mouse: (0.0, 0.0), mouse_goal: (0.0, 0.0), glow: 0.0, glow_goal: 0.0, known: false, last: Instant::now(), beat: None };
        Ok(Island { key, fill: rect, back, frame, icons: RefCell::new(None), glass, motion: Cell::new(motion), was, layout, moved, left })
    }

    /// Voile sombre, de 0 à 1.
    pub fn shade(&self, veil: f32) {
        let _ = self.glass.tint.SetColor(color(0.34 + 0.60 * veil, 12));
        let _ = self.glass.tint_low.SetColor(color(0.46 + 0.50 * veil, 6));
    }

    /// Rend à la barre de Windows tout ce qui a été changé.
    pub fn end(&self) {
        self.rest();
        let _ = self.frame.RemoveLayoutUpdated(self.layout);
        if let Ok(p) = self.frame.cast::<UIElement>() {
            let _ = p.RemovePointerMoved(self.moved);
            let _ = p.RemovePointerExited(self.left);
        }
        let _ = ElementCompositionPreview::SetElementChildVisual(&self.back, None::<&Visual>);
        let _ = self.fill.SetMargin(self.was.0);
        let _ = self.fill.SetRadiusX(self.was.1);
        let _ = self.fill.SetRadiusY(self.was.2);
    }

    fn icons(&self) -> Option<UIElement> {
        if let Some(i) = self.icons.try_borrow().ok().and_then(|i| i.clone()) {
            return Some(i);
        }
        let i = below(&self.frame.cast().ok()?, "TaskbarFrameRepeater", 2)?;
        if let Ok(mut s) = self.icons.try_borrow_mut() {
            *s = Some(i.clone());
        }
        Some(i)
    }

    /// Du bord gauche de la première application au bord droit de la dernière.
    fn extent(&self) -> Option<(f32, f32)> {
        let icons: DependencyObject = self.icons()?.cast().ok()?;
        let wide = self.back.cast::<FrameworkElement>().and_then(|f| f.ActualWidth()).ok()? as f32;
        // Sa place, s'il est visible. Une place gardée pour plus tard attend loin de l'écran.
        let place = |c: &DependencyObject| -> Option<Item> {
            let e = c.cast::<UIElement>().ok()?;
            let w = c.cast::<FrameworkElement>().and_then(|f| f.ActualWidth()).unwrap_or(0.0) as f32;
            if w < 8.0 || e.Visibility() != Ok(Visibility::Visible) {
                return None;
            }
            let p = e.TransformToVisual(&self.back).and_then(|t| t.TransformPoint(Point { X: 0.0, Y: 0.0 })).ok()?;
            (p.X >= -1.0 && p.X + w <= wide + 1.0).then(|| Item { kind: class(c), left: p.X, right: p.X + w })
        };
        let mut items = vec![];
        for i in 0..VisualTreeHelper::GetChildrenCount(&icons).ok()? {
            let Ok(c) = VisualTreeHelper::GetChild(&icons, i) else { continue };
            let Some(item) = place(&c) else { continue };
            // La recherche se cache dans un élément qui reste là même quand elle est masquée : c'est son bouton qui compte.
            if !item.kind.ends_with("Button") {
                items.extend(button_in(&c, 6).and_then(|b| place(&b)));
            }
            items.push(item);
        }
        note(&items, wide);
        span(&items)
    }

    /// Les applications ont-elles bougé ?
    pub fn measure(&self) {
        let Some(goal) = self.extent() else { return };
        let mut m = self.motion.get();
        if m.known && (m.goal.0 - goal.0).abs() < 0.5 && (m.goal.1 - goal.1).abs() < 0.5 {
            return;
        }
        m.goal = goal;
        if !std::mem::replace(&mut m.known, true) {
            m.now = goal;
            let _ = self.fill.SetOpacity(1.0);
        }
        self.motion.set(m);
        self.place();
        self.run();
    }

    fn follow(&self, e: &PointerRoutedEventArgs) -> Result<()> {
        let p = e.GetCurrentPoint(&self.back)?.Position()?;
        let mut m = self.motion.get();
        let near = p.X > m.now.0 - 40.0 && p.X < m.now.1 + 40.0;
        m.mouse_goal = (p.X, p.Y);
        if m.glow < 0.02 {
            m.mouse = m.mouse_goal;
        }
        m.glow_goal = if near { 1.0 } else { 0.0 };
        self.motion.set(m);
        self.run();
        Ok(())
    }
    fn dim(&self) {
        let mut m = self.motion.get();
        m.glow_goal = 0.0;
        self.motion.set(m);
        self.run();
    }

    fn place(&self) {
        let m = self.motion.get();
        let size = self.back.cast::<FrameworkElement>().and_then(|f| Ok((f.ActualWidth()?, f.ActualHeight()?)));
        let Ok((w, h)) = size else { return };
        // Une barre alignée à gauche, ou pleine, touche le bord de l'écran : l'arrondi doit rester visible.
        let (l, r) = ((m.now.0 - SIDE).max(TOP), (m.now.1 + SIDE).min(w as f32 - TOP));
        let height = h as f32 - 2.0 * TOP;
        let _ = self.fill.SetMargin(Thickness { Left: l as f64, Top: TOP as f64, Right: (w - r as f64).max(0.0), Bottom: TOP as f64 });
        let _ = self.fill.SetRadiusX(ROUND as f64);
        let _ = self.fill.SetRadiusY(ROUND as f64);
        let _ = self.glass.place(l, r - l, height);
        let at = vec2(m.mouse.0 - l, m.mouse.1 - TOP);
        let _ = self.glass.light.SetEllipseCenter(at);
        let _ = self.glass.edge.SetEllipseCenter(at);
        let _ = self.glass.halo.SetOpacity(m.glow);
    }

    /// Suit le mouvement image par image, seulement pendant qu'il dure.
    fn run(&self) {
        let mut m = self.motion.get();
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
        self.motion.set(m);
        if m.beat.is_none() {
            // Sans rythme, autant aller droit au but.
            (m.now, m.mouse, m.glow) = (m.goal, m.mouse_goal, m.glow_goal);
            self.motion.set(m);
            self.place();
        }
    }
    fn rest(&self) {
        let mut m = self.motion.get();
        if let Some(b) = m.beat.take() {
            let _ = CompositionTarget::RemoveRendering(b);
        }
        self.motion.set(m);
    }

    fn tick(&self) {
        let mut m = self.motion.get();
        let now = Instant::now();
        let dt = now.duration_since(std::mem::replace(&mut m.last, now)).as_secs_f32().min(0.05);
        // Chaque valeur rejoint la sienne en ralentissant.
        let to = |a: &mut f32, b: f32, speed: f32, near: f32| {
            *a += (b - *a) * (1.0 - (-dt * speed).exp());
            if (b - *a).abs() < near {
                *a = b;
            }
            *a == b
        };
        let still = [
            to(&mut m.now.0, m.goal.0, 13.0, 0.2),
            to(&mut m.now.1, m.goal.1, 13.0, 0.2),
            to(&mut m.mouse.0, m.mouse_goal.0, 24.0, 0.3),
            to(&mut m.mouse.1, m.mouse_goal.1, 24.0, 0.3),
            to(&mut m.glow, m.glow_goal, 9.0, 0.005),
        ];
        self.motion.set(m);
        self.place();
        if still.iter().all(|s| *s) {
            self.rest();
        }
    }
}

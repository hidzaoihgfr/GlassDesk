//! Le verre : un fond flou, une teinte sombre, un liseré, et un halo là où passe la souris.
use crate::liens::*;
use std::sync::{Arc, Mutex};
use windows_core::{Interface, Result, HSTRING};
use windows_numerics::Vector2;

/// Espace au-dessus et au-dessous d'une bulle, et arrondi, en points.
pub const TOP: f32 = 2.0;
pub const ROUND: f32 = 14.0;

/// Ce qu'il y a derrière la barre, en flou. `tint` : noirceur, de 0 à 1. `plain` : la même, quand Windows coupe la transparence.
pub fn blur(tint: f64, plain: u8) -> Result<Brush> {
    let black = |a: u8| Color { A: a, R: 0, G: 0, B: 0 };
    let b = AcrylicBrush::new()?;
    b.SetBackgroundSource(AcrylicBackgroundSource::HostBackdrop)?;
    b.SetTintColor(black(255))?;
    b.SetTintOpacity(tint)?;
    b.SetFallbackColor(black(plain))?;
    b.cast()
}

/// Le même flou pour tout un panneau : les couleurs de derrière passent, assombries juste ce qu'il faut pour bien lire.
pub struct Blur {
    pub brush: AcrylicBrush,
    theirs: Arc<Mutex<Theirs>>,
}
/// Ce que Windows voulait y mettre : sa couleur et sa force, celle de secours, et la clarté. Il retouche ce flou en montrant une
/// notification, ou en passant du sombre au clair.
#[derive(Default)]
struct Theirs {
    tint: Option<Color>,
    force: Option<f64>,
    plain: Option<Color>,
    light: Option<f64>,
}
impl Blur {
    /// `source` : ce qu'il floute.
    pub fn new(source: AcrylicBackgroundSource) -> Result<Blur> {
        let (brush, theirs) = (AcrylicBrush::new()?, Arc::<Mutex<Theirs>>::default());
        brush.SetBackgroundSource(source)?;
        hold(&brush)?;
        for p in [AcrylicBrush::TintColorProperty()?, AcrylicBrush::TintOpacityProperty()?, XamlCompositionBrushBase::FallbackColorProperty()?, AcrylicBrush::TintLuminosityOpacityProperty()?] {
            let theirs = theirs.clone();
            let back = DependencyPropertyChangedCallback::new(move |on, _| {
                if let Some(Ok(b)) = on.as_ref().map(|o| o.cast::<AcrylicBrush>()) {
                    if let (Ok(new), Ok(mut t)) = (hold(&b), theirs.try_lock()) {
                        *t = Theirs { tint: new.tint.or(t.tint), force: new.force.or(t.force), plain: new.plain.or(t.plain), light: new.light.or(t.light) };
                    }
                }
                Ok(())
            });
            brush.cast::<DependencyObject>()?.RegisterPropertyChangedCallback(&p, &back)?;
        }
        Ok(Blur { brush, theirs })
    }
    /// Windows a changé de flou : ce qu'il voulait mettre dans l'ancien ne compte plus.
    pub fn forget(&self) {
        if let Ok(mut t) = self.theirs.try_lock() {
            *t = Theirs::default();
        }
    }
    /// Donne à ce flou de Windows ce que Windows voulait y mettre pendant que le nôtre prenait sa place.
    pub fn hand_over(&self, to: &AcrylicBrush) -> Result<()> {
        let t = self.theirs.try_lock().map(|mut t| std::mem::take(&mut *t)).unwrap_or_default();
        t.tint.map_or(Ok(()), |c| to.SetTintColor(c))?;
        t.force.map_or(Ok(()), |f| to.SetTintOpacity(f))?;
        t.plain.map_or(Ok(()), |c| to.SetFallbackColor(c))?;
        t.light.map_or(Ok(()), |l| set_light(to, l))
    }
}
fn light(b: &AcrylicBrush) -> Option<f64> {
    let v = b.cast::<DependencyObject>().and_then(|d| d.GetValue(&AcrylicBrush::TintLuminosityOpacityProperty()?));
    v.and_then(|v| v.cast::<IPropertyValue>()).and_then(|v| v.GetDouble()).ok()
}
fn set_light(b: &AcrylicBrush, l: f64) -> Result<()> {
    b.cast::<DependencyObject>()?.SetValue(&AcrylicBrush::TintLuminosityOpacityProperty()?, &PropertyValue::CreateDouble(l)?)
}
/// Ce flou redevient le nôtre. Renvoie ce qui avait changé.
fn hold(b: &AcrylicBrush) -> Result<Theirs> {
    // Assez sombre pour lire du blanc par-dessus un ciel clair.
    const TINT: f64 = 0.55;
    let black = |a: u8| Color { A: a, R: 0, G: 0, B: 0 };
    let new = Theirs {
        tint: Some(b.TintColor()?).filter(|c| *c != black(255)),
        force: Some(b.TintOpacity()?).filter(|f| *f != TINT),
        plain: Some(b.FallbackColor()?).filter(|c| *c != black(236)),
        light: light(b).filter(|l| *l != 0.0),
    };
    if new.tint.is_some() {
        b.SetTintColor(black(255))?;
    }
    if new.force.is_some() {
        b.SetTintOpacity(TINT)?;
    }
    if new.plain.is_some() {
        b.SetFallbackColor(black(236))?;
    }
    // Sans cela, Windows y ajoute de lui-même un gris presque opaque.
    if light(b) != Some(0.0) {
        set_light(b, 0.0)?;
    }
    Ok(new)
}
/// Un liseré qui prend la lumière en haut à gauche, et la rend un peu en bas à droite. `force` : de 0 à 1.
pub fn rim(force: f32) -> Result<Brush> {
    let b = LinearGradientBrush::new()?;
    b.SetStartPoint(Point { X: 0.0, Y: 0.0 })?;
    b.SetEndPoint(Point { X: 0.35, Y: 1.0 })?;
    let g: GradientBrush = b.cast()?;
    for (at, a) in [(0.0, 0.46), (0.5, 0.10), (1.0, 0.24)] {
        let s = GradientStop::new()?;
        s.SetOffset(at)?;
        s.SetColor(color(a * force, 255))?;
        g.GradientStops()?.Append(&s)?;
    }
    b.cast()
}

/// Le dessin du verre, sous les icônes, par le compositeur de Windows.
pub struct Glass {
    pub root: ContainerVisual,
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
    /// `corner` : l'arrondi de ses coins. `shine` : la force de son liseré, 1 pour la barre.
    pub fn new(c: &Compositor, corner: f32, shine: f32) -> Result<Glass> {
        let (full, line) = (c.CreateRoundedRectangleGeometry()?, c.CreateRoundedRectangleGeometry()?);
        full.SetCornerRadius(vec2(corner, corner))?;
        line.SetCornerRadius(vec2(corner - 0.5, corner - 0.5))?;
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
        stroke(&body, &slope(&[(0.0, color(0.46 * shine, 255)), (0.45, color(0.10 * shine, 255)), (1.0, color(0.24 * shine, 255))])?.0.cast()?, 1.0)?;
        // Le halo et le liseré éclairé, là où passe la souris.
        let light = round(130.0, 80.0, &[(0.0, color(0.36, 255)), (0.42, color(0.12, 255)), (1.0, color(0.0, 255))])?;
        let edge = round(110.0, 90.0, &[(0.0, color(0.95, 255)), (0.35, color(0.45, 255)), (1.0, color(0.0, 255))])?;
        fill(&halo, &light.cast()?)?;
        stroke(&halo, &edge.cast()?, 1.4)?;
        halo.SetOpacity(0.0)?;
        let root = c.CreateContainerVisual()?;
        root.Children()?.InsertAtTop(&body)?;
        root.Children()?.InsertAtTop(&halo)?;
        let mut stops = stops.into_iter();
        let missing = || windows_core::Error::from(windows_core::HRESULT(-1));
        Ok(Glass { root, body, halo, full, line, tint: stops.next().ok_or_else(missing)?, tint_low: stops.next().ok_or_else(missing)?, light, edge })
    }

    /// Dans la barre, une bulle de cette largeur. `mouse` : où elle est, dans le même repère que `left`. `glow` : la force du halo, de 0 à 1.
    pub fn place(&self, left: f32, width: f32, height: f32, mouse: (f32, f32), glow: f32) -> Result<()> {
        self.lay((left, TOP), (width, height), mouse, glow)
    }
    /// N'importe où.
    pub fn lay(&self, (left, top): (f32, f32), (width, height): (f32, f32), mouse: (f32, f32), glow: f32) -> Result<()> {
        let size = vec2(width.max(1.0), height.max(1.0));
        self.root.SetOffset(windows_numerics::Vector3 { X: left, Y: top, Z: 0.0 })?;
        for v in [&self.body, &self.halo] {
            v.SetSize(size)?;
        }
        self.full.SetSize(size)?;
        self.line.SetSize(vec2((size.X - 1.0).max(1.0), (size.Y - 1.0).max(1.0)))?;
        let at = vec2(mouse.0 - left, mouse.1 - top);
        self.light.SetEllipseCenter(at)?;
        self.edge.SetEllipseCenter(at)?;
        self.halo.SetOpacity(glow)
    }

    /// Prend toute la place de cet élément, et la suit quoi que Windows en fasse. Tout se passe dans le compositeur : il n'y a rien à
    /// faire à chaque image.
    pub fn follow(&self, on: &UIElement) -> Result<()> {
        let c = self.root.Compositor()?;
        let host: CompositionObject = ElementCompositionPreview::GetElementVisual(on)?.cast()?;
        let tie = |what: CompositionObject, name: &str, how: &str| -> Result<()> {
            let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(how))?;
            let a: CompositionAnimation = e.cast()?;
            a.SetReferenceParameter(&HSTRING::from("host"), &host)?;
            what.StartAnimation(&HSTRING::from(name), &a)
        };
        for v in [self.root.cast()?, self.body.cast()?, self.halo.cast()?, self.full.cast()?] {
            tie(v, "Size", "host.Size")?;
        }
        tie(self.line.cast()?, "Size", "host.Size - Vector2(1, 1)")
    }
    /// De quoi amener la lumière sous la souris.
    pub fn aim(&self) -> impl Fn(Point) + 'static {
        let (light, edge) = (self.light.clone(), self.edge.clone());
        move |p| {
            let _ = light.SetEllipseCenter(vec2(p.X, p.Y));
            let _ = edge.SetEllipseCenter(vec2(p.X, p.Y));
        }
    }
    /// La lumière de la souris, à allumer ou à éteindre.
    pub fn halo(&self) -> ShapeVisual {
        self.halo.clone()
    }

    /// Voile sombre, de 0 à 1.
    pub fn shade(&self, veil: f32) {
        let _ = self.tint.SetColor(color(0.34 + 0.60 * veil, 12));
        let _ = self.tint_low.SetColor(color(0.46 + 0.50 * veil, 6));
    }
}

/// Allume ou éteint la lumière de la souris, en douceur.
pub fn light_up(halo: &ShapeVisual, on: bool) -> Result<()> {
    let a = halo.Compositor()?.CreateScalarKeyFrameAnimation()?;
    a.InsertKeyFrame(1.0, if on { 1.0 } else { 0.0 })?;
    a.SetDuration(TimeSpan { Duration: 2_500_000 })?;
    halo.StartAnimation(&HSTRING::from("Opacity"), &a)
}

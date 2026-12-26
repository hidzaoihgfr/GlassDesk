//! Le verre : un fond flou, une teinte sombre, un liseré, et un halo là où passe la souris.
use crate::liens::*;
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
    /// `corner` : l'arrondi de ses coins.
    pub fn new(c: &Compositor, corner: f32) -> Result<Glass> {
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

    /// Prend toute la place de cet élément, et la suit quoi que Windows en fasse. Sa lumière suit la souris au-dessus de `over`. Tout
    /// se passe dans le compositeur : il n'y a rien à faire à chaque image.
    pub fn follow(&self, on: &UIElement, over: &UIElement) -> Result<()> {
        let c = self.root.Compositor()?;
        let host: CompositionObject = ElementCompositionPreview::GetElementVisual(on)?.cast()?;
        let mouse: CompositionObject = ElementCompositionPreview::GetPointerPositionPropertySet(over)?.cast()?;
        let tie = |what: CompositionObject, name: &str, how: &str| -> Result<()> {
            let e = c.CreateExpressionAnimationWithExpression(&HSTRING::from(how))?;
            let a: CompositionAnimation = e.cast()?;
            a.SetReferenceParameter(&HSTRING::from("host"), &host)?;
            a.SetReferenceParameter(&HSTRING::from("mouse"), &mouse)?;
            what.StartAnimation(&HSTRING::from(name), &a)
        };
        for v in [self.root.cast()?, self.body.cast()?, self.halo.cast()?, self.full.cast()?] {
            tie(v, "Size", "host.Size")?;
        }
        tie(self.line.cast()?, "Size", "host.Size - Vector2(1, 1)")?;
        for b in [&self.light, &self.edge] {
            tie(b.cast()?, "EllipseCenter", "Vector2(mouse.Position.X, mouse.Position.Y)")?;
        }
        Ok(())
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

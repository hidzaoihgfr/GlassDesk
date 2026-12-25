//! La musique, à gauche de la barre : la pochette, le titre, les boutons et l'avancée du morceau.
//! GlassDesk dit ce qui joue. Ici, on le montre, et on lui rapporte les clics.
use crate::ilot::to;
use crate::liens::*;
use crate::plan::{self, clock, Plan, Spot, COVER, KEY, LINE, PAD};
use crate::verre::TOP;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::Instant;
use windows_core::{Interface, Result, HSTRING};
use windows_numerics::Vector2;

/// Ce que porte un envoi de GlassDesk : le morceau, ou sa pochette. Les mêmes que dans `src/win/musique.rs`.
const SONG: usize = 1;
const PICTURE: usize = 2;
/// Côté de la pochette envoyée, en pixels.
const SIDE: usize = 96;
/// La plus petite place des textes : « Volume 100 % » doit y tenir, même sous un titre court.
const LEAST: f32 = 74.0;
/// Un clic ou la molette, rapportés à GlassDesk. Le même que dans `src/win/zone.rs`.
const PLAYER: u32 = WM_APP + 5;

/// Un morceau, tel que GlassDesk le décrit.
#[derive(Clone)]
pub struct Song {
    shown: bool,
    playing: bool,
    /// Précédent, pause et suivant : ce que ce lecteur sait faire, puis avancer dans le morceau.
    can: [bool; 4],
    /// Où il en était à cet instant, et sa durée, en secondes. Durée nulle : inconnue.
    at: f64,
    since: Instant,
    long: f64,
    title: String,
    artist: String,
}

impl Song {
    fn read(t: &str) -> Option<Song> {
        let mut l = t.split('\n');
        let mut n = || l.next()?.parse::<i64>().ok();
        let (flags, at, long) = (n()?, n()?, n()?);
        let on = |bit: i64| flags >> bit & 1 == 1;
        let (title, artist) = (l.next()?.to_string(), l.next()?.to_string());
        Some(Song { shown: on(0), playing: on(1), can: [on(2), on(3), on(4), on(5)], at: at as f64 / 1000.0, since: Instant::now(), long: long as f64 / 1000.0, title, artist })
    }
    fn now(&self) -> f64 {
        let t = self.at + if self.playing { self.since.elapsed().as_secs_f64() } else { 0.0 };
        if self.long > 0.0 { t.clamp(0.0, self.long) } else { t.max(0.0) }
    }
}

/// Ce que GlassDesk a dit en dernier, pour tous les écrans.
#[derive(Clone, Default)]
struct Heard {
    /// Sa fenêtre, à qui rapporter les clics.
    teller: isize,
    song: Option<Rc<Song>>,
    picture: Rc<Vec<u8>>,
    /// Le volume, montré un instant quand la molette tourne.
    volume: Option<u8>,
    /// Dernier clic sur la pochette.
    opened: Option<Instant>,
}
thread_local!(static HEARD: RefCell<Heard> = RefCell::default());

fn heard() -> Heard {
    HEARD.with(|h| h.try_borrow().map(|h| h.clone()).unwrap_or_default())
}
fn hear(f: impl FnOnce(&mut Heard)) {
    HEARD.with(|h| {
        if let Ok(mut h) = h.try_borrow_mut() {
            f(&mut h);
        }
    });
}

/// Un envoi de GlassDesk. `false` : il n'est pas pour nous.
pub unsafe fn receive(teller: isize, what: &COPYDATASTRUCT) -> bool {
    if what.lpData.is_null() || what.cbData as usize > 1 << 20 {
        return false;
    }
    let b = std::slice::from_raw_parts(what.lpData as *const u8, what.cbData as usize);
    match what.dwData {
        SONG => {
            let Some(s) = std::str::from_utf8(b).ok().and_then(Song::read) else { return false };
            hear(|h| (h.teller, h.song) = (teller, Some(Rc::new(s))));
        }
        PICTURE => hear(|h| h.picture = Rc::new(if b.len() == SIDE * SIDE * 4 { b.to_vec() } else { vec![] })),
        _ => return false,
    }
    true
}
pub fn set_volume(v: Option<u8>) {
    hear(|h| h.volume = v);
}
/// La pochette vient-elle d'être touchée ? Rien d'autre ne permet de faire passer une fenêtre devant.
pub fn wants_player() -> bool {
    heard().opened.is_some_and(|t| t.elapsed().as_secs() < 3)
}
/// GlassDesk s'est fermé.
pub fn forget() {
    hear(|h| *h = Heard::default());
}
/// Si le morceau avance, le temps entre deux pas de sa ligne, en millièmes de seconde : assez court pour qu'on ne voie
/// jamais un pas, et pas plus souvent que nécessaire.
pub fn pace() -> Option<u32> {
    heard().song.filter(|s| s.shown && s.playing).map(|s| if s.long > 0.0 { (s.long * 0.6).clamp(33.0, 200.0) as u32 } else { 200 })
}

fn white(a: f32) -> Result<SolidColorBrush> {
    SolidColorBrush::CreateInstanceWithColor(Color { A: (a * 255.0) as u8, R: 255, G: 255, B: 255 })
}
fn put(on: &Canvas, e: &UIElement, x: f32, y: f32) -> Result<()> {
    Canvas::SetLeft(e, x as f64)?;
    Canvas::SetTop(e, y as f64)?;
    on.cast::<Panel>()?.Children()?.Append(e)
}
fn label(size: f64, weight: u16, light: f32, most: f64) -> Result<TextBlock> {
    let t = TextBlock::new()?;
    t.SetFontFamily(&FontFamily::CreateInstanceWithName(&HSTRING::from("Segoe UI Variable Text, Segoe UI"))?)?;
    t.SetFontSize(size)?;
    t.SetFontWeight(FontWeight { Weight: weight })?;
    t.SetForeground(&white(light)?)?;
    t.SetTextWrapping(TextWrapping::NoWrap)?;
    t.SetTextTrimming(TextTrimming::CharacterEllipsis)?;
    t.SetMaxWidth(most)?;
    t.SetIsHitTestVisible(false)?;
    Ok(t)
}
fn write(t: &TextBlock, s: &str) {
    if t.Text().map(|now| now != s).unwrap_or(true) {
        let _ = t.SetText(&HSTRING::from(s));
    }
}
/// La largeur que prendrait ce texte.
fn width(t: &TextBlock) -> f32 {
    let _ = t.Measure(Size { Width: 4000.0, Height: 400.0 });
    t.DesiredSize().map(|s| s.Width.ceil()).unwrap_or(0.0)
}

fn block(x: f32, y: f32, w: f32, h: f32) -> Result<Rectangle> {
    let r = Rectangle::new()?;
    r.SetWidth(w as f64)?;
    r.SetHeight(h as f64)?;
    r.SetRadiusX(1.0)?;
    r.SetRadiusY(1.0)?;
    r.SetFill(&white(1.0)?)?;
    Canvas::SetLeft(&r, x as f64)?;
    Canvas::SetTop(&r, y as f64)?;
    Ok(r)
}
fn triangle(p: [(f32, f32); 3]) -> Result<Polygon> {
    let (t, all, ink) = (Polygon::new()?, PointCollection::new()?, white(1.0)?);
    for (x, y) in p {
        all.Append(Point { X: x, Y: y })?;
    }
    t.SetPoints(&all)?;
    t.SetFill(&ink)?;
    t.SetStroke(&ink)?;
    t.SetStrokeThickness(1.8)?;
    t.SetStrokeLineJoin(PenLineJoin::Round)?;
    Ok(t)
}

/// Un bouton : sa pastille, qui s'éclaire sous la souris, et ses dessins, qui se fondent l'un dans l'autre.
struct Button {
    face: Border,
    light: SolidColorBrush,
    drawings: Vec<(UIElement, ScaleTransform)>,
}

impl Button {
    /// Chaque dessin est un groupe de formes, un seul est visible à la fois.
    fn new(drawings: Vec<Vec<UIElement>>) -> Result<Button> {
        let (face, on, light) = (Border::new()?, Canvas::new()?, white(0.0)?);
        let side = KEY as f64 - 2.0;
        face.SetWidth(side)?;
        face.SetHeight(side)?;
        let r = 9.0;
        face.SetCornerRadius(CornerRadius { TopLeft: r, TopRight: r, BottomRight: r, BottomLeft: r })?;
        face.SetBackground(&light)?;
        face.SetIsHitTestVisible(false)?;
        let mut all = vec![];
        for d in drawings {
            let (one, size) = (Canvas::new()?, ScaleTransform::new()?);
            for shape in d {
                one.cast::<Panel>()?.Children()?.Append(&shape)?;
            }
            size.SetCenterX(side / 2.0)?;
            size.SetCenterY(side / 2.0)?;
            one.SetRenderTransform(&size)?;
            on.cast::<Panel>()?.Children()?.Append(&one)?;
            all.push((one.cast()?, size));
        }
        face.SetChild(&on)?;
        Ok(Button { face, light, drawings: all })
    }
    /// `which` : le dessin montré, ou entre deux. `can` et `over` : sa force, et celle de sa pastille.
    fn show(&self, left: f32, which: f32, can: f32, over: f32) {
        let _ = Canvas::SetLeft(&self.face, left as f64);
        for (i, (d, size)) in self.drawings.iter().enumerate() {
            let seen = (1.0 - (which - i as f32).abs()).clamp(0.0, 1.0) as f64;
            let _ = d.SetOpacity(seen);
            let _ = size.SetScaleX(0.6 + 0.4 * seen);
            let _ = size.SetScaleY(0.6 + 0.4 * seen);
        }
        let _ = self.face.SetOpacity(can as f64);
        let _ = self.light.SetColor(Color { A: (over.clamp(0.0, 1.0) * 255.0) as u8, R: 255, G: 255, B: 255 });
    }
}

/// La ligne d'avancée. Dessinée par le compositeur de Windows, elle glisse sans s'arrêter aux points de l'écran.
struct Line {
    root: ShapeVisual,
    full: CompositionRoundedRectangleGeometry,
    done: CompositionRoundedRectangleGeometry,
    ink: CompositionColorBrush,
}

impl Line {
    fn new(on: &UIElement) -> Result<Line> {
        let c = ElementCompositionPreview::GetElementVisual(on)?.Compositor()?;
        let root = c.CreateShapeVisual()?;
        let shape = |light: f32| -> Result<(CompositionRoundedRectangleGeometry, CompositionColorBrush)> {
            let (g, b) = (c.CreateRoundedRectangleGeometry()?, c.CreateColorBrushWithColor(ink(light))?);
            let s = c.CreateSpriteShapeWithGeometry(&g)?;
            s.SetFillBrush(&b)?;
            root.Shapes()?.Append(&s)?;
            Ok((g, b))
        };
        let ((full, _), (done, ink)) = (shape(0.22)?, shape(1.0)?);
        ElementCompositionPreview::SetElementChildVisual(on, &root)?;
        Ok(Line { root, full, done, ink })
    }
    /// `wide`, `high` : la taille de la bulle. `part` : ce qui est rempli, de 0 à 1.
    fn show(&self, wide: f32, high: f32, part: f32, thick: f32, light: f32, seen: f32) -> Result<()> {
        let (w, h) = ((wide - 2.0 * LINE).max(0.0), 2.0 + thick);
        self.root.SetSize(Vector2 { X: wide.max(1.0), Y: high.max(1.0) })?;
        self.root.SetOpacity(seen)?;
        self.ink.SetColor(ink(light))?;
        for (g, w) in [(&self.full, w), (&self.done, w * part.clamp(0.0, 1.0))] {
            g.SetOffset(Vector2 { X: LINE, Y: high - 5.0 - thick / 2.0 })?;
            g.SetSize(Vector2 { X: w, Y: h })?;
            g.SetCornerRadius(Vector2 { X: h / 2.0, Y: h / 2.0 })?;
        }
        Ok(())
    }
}
fn ink(a: f32) -> Color {
    Color { A: (a.clamp(0.0, 1.0) * 255.0) as u8, R: 255, G: 255, B: 255 }
}

/// Tout ce qui glisse d'une valeur à l'autre, au lieu de sauter. De 0 à 1, sauf le temps et les places.
#[derive(Clone, Copy, Default)]
struct Glide {
    /// Le temps écrit, en secondes, et la part du morceau déjà passée.
    at: f32,
    part: f32,
    /// Le volume, et combien il se montre à la place de l'avancée.
    volume: f32,
    loud: f32,
    line: f32,
    thick: f32,
    /// Où sont les boutons et le temps.
    keys: f32,
    time: f32,
    /// Lecture ou pause, puis la pastille et la force de chaque bouton.
    pause: f32,
    over: [f32; 3],
    can: [f32; 3],
    /// Le titre et la pochette : ceux d'avant s'effacent, puis les nouveaux apparaissent.
    fresh: f32,
}

/// Ce qui se voit dans la bulle, sur un écran.
pub struct Music {
    on: Panel,
    all: Canvas,
    picture: Rectangle,
    note: TextBlock,
    title: TextBlock,
    artist: TextBlock,
    /// Prend la place de l'artiste pendant que la molette tourne.
    level: TextBlock,
    time: TextBlock,
    buttons: [Button; 3],
    line: Line,
    /// Largeur des textes et du temps, mesurées à chaque morceau.
    sizes: Cell<(f32, f32)>,
    plan: Cell<Plan>,
    high: Cell<f32>,
    over: Cell<Option<Spot>>,
    down: Cell<Option<Spot>>,
    drawn: RefCell<Option<Rc<Vec<u8>>>>,
    glide: Cell<Glide>,
    /// L'ancien morceau est en train de s'effacer, et le nouveau vient de prendre sa place.
    leaving: Cell<bool>,
    changed: Cell<bool>,
}

impl Music {
    /// `on` : la grille de la barre. `key` : le numéro de l'îlot, pour le retrouver depuis les rappels.
    pub fn new(key: u64, on: &Panel) -> Result<Music> {
        let all = Canvas::new()?;
        let e: UIElement = all.cast()?;
        // Transparent, mais touché par la souris.
        all.SetBackground(&white(0.0)?)?;
        all.SetHorizontalAlignment(HorizontalAlignment::Left)?;
        all.SetVerticalAlignment(VerticalAlignment::Top)?;
        e.SetOpacity(0.0)?;
        e.SetVisibility(Visibility::Collapsed)?;
        let side = COVER as f64;
        let picture = Rectangle::new()?;
        picture.SetWidth(side)?;
        picture.SetHeight(side)?;
        picture.SetRadiusX(8.0)?;
        picture.SetRadiusY(8.0)?;
        picture.SetStroke(&white(0.16)?)?;
        picture.SetStrokeThickness(1.0)?;
        picture.SetIsHitTestVisible(false)?;
        let note = label(15.0, 400, 0.8, 40.0)?;
        note.SetFontFamily(&FontFamily::CreateInstanceWithName(&HSTRING::from("Segoe Fluent Icons, Segoe MDL2 Assets"))?)?;
        note.SetText(&HSTRING::from("\u{E8D6}"))?;
        let (title, artist, time) = (label(12.0, 600, 1.0, 150.0)?, label(11.0, 400, 0.72, 150.0)?, label(11.0, 400, 0.84, 120.0)?);
        let level = label(11.0, 400, 0.72, 150.0)?;
        let back = vec![block(7.0, 8.0, 2.0, 12.0)?.cast()?, triangle([(20.0, 9.0), (20.0, 19.0), (12.0, 14.0)])?.cast()?];
        let play = vec![triangle([(10.5, 8.5), (10.5, 19.5), (19.5, 14.0)])?.cast()?];
        let pause = vec![block(8.0, 8.0, 4.0, 12.0)?.cast()?, block(16.0, 8.0, 4.0, 12.0)?.cast()?];
        let next = vec![triangle([(8.0, 9.0), (8.0, 19.0), (16.0, 14.0)])?.cast()?, block(19.0, 8.0, 2.0, 12.0)?.cast()?];
        let buttons = [Button::new(vec![back])?, Button::new(vec![play, pause])?, Button::new(vec![next])?];
        let line = Line::new(&e)?;
        for (e, x, y) in [(picture.cast()?, PAD, 5.0), (note.cast()?, 14.5, 13.5), (title.cast()?, 0.0, 5.0), (artist.cast()?, 0.0, 20.0), (level.cast()?, 0.0, 20.0), (time.cast::<UIElement>()?, 0.0, 13.0)] {
            put(&all, &e, x, y)?;
        }
        for b in &buttons {
            put(&all, &b.face.cast()?, 0.0, 6.0)?;
        }
        // Rien n'est tenu ici : l'îlot est retrouvé à chaque fois, s'il existe encore.
        let hook = move |f: fn(&Music, &PointerRoutedEventArgs)| {
            PointerEventHandler::new(move |_, e| {
                if let Some(e) = e.as_ref() {
                    crate::with_island(key, |i| {
                        if let Some(m) = i.music() {
                            f(&m, e);
                            i.run();
                        }
                    });
                }
                Ok(())
            })
        };
        e.PointerMoved(&hook(|m, e| m.hover(m.under(e))))?;
        e.PointerExited(&hook(|m, _| {
            m.down.set(None);
            m.hover(None);
        }))?;
        e.PointerPressed(&hook(Music::press))?;
        e.PointerReleased(&hook(Music::release))?;
        e.PointerWheelChanged(&hook(|m, e| {
            let turn = e.GetCurrentPoint(&m.all).and_then(|p| p.Properties()?.MouseWheelDelta()).unwrap_or(0);
            if turn != 0 {
                tell(5, turn as isize);
                let _ = e.SetHandled(true);
            }
        }))?;
        // Par-dessus toute la barre, quel que soit son découpage.
        let f: FrameworkElement = all.cast()?;
        Grid::SetColumnSpan(&f, 16)?;
        Grid::SetRowSpan(&f, 16)?;
        on.Children()?.Append(&e)?;
        let m = Music {
            on: on.clone(),
            all,
            picture,
            note,
            title,
            artist,
            level,
            time,
            buttons,
            line,
            sizes: Cell::default(),
            plan: Cell::default(),
            high: Cell::new(44.0),
            over: Cell::new(None),
            down: Cell::new(None),
            drawn: RefCell::new(None),
            glide: Cell::default(),
            leaving: Cell::new(false),
            changed: Cell::new(false),
        };
        m.read();
        Ok(m)
    }

    pub fn end(&self) {
        let mut at = 0;
        if let (Ok(all), Ok(e)) = (self.on.Children(), self.all.cast::<UIElement>()) {
            if all.IndexOf(&e, &mut at).unwrap_or(false) {
                let _ = all.RemoveAt(at);
            }
        }
    }

    /// Prend le dernier morceau annoncé. S'il est nouveau, l'ancien s'efface d'abord.
    pub fn read(&self) {
        let h = heard();
        let Some(s) = &h.song else { return };
        let same = self.drawn.try_borrow().is_ok_and(|d| d.as_ref().is_some_and(|d| Rc::ptr_eq(d, &h.picture)));
        let other = !same || self.title.Text().map(|t| t != s.title.as_str()).unwrap_or(true);
        if other && self.glide.get().fresh > 0.0 {
            return self.leaving.set(true);
        }
        write(&self.title, &s.title);
        if !same {
            let _ = self.draw(&h.picture);
            if let Ok(mut d) = self.drawn.try_borrow_mut() {
                *d = Some(h.picture.clone());
            }
        }
        // Caché faute de place, un texte n'a plus de largeur : il reparaît le temps de la mesurer.
        for t in [&self.title, &self.artist, &self.time] {
            let _ = t.SetVisibility(Visibility::Visible);
        }
        // Le temps garde la place de sa plus longue écriture : la bulle ne tremble pas à chaque seconde.
        write(&self.time, &if s.long > 0.0 { format!("{0} / {0}", clock(s.long)) } else { String::new() });
        write(&self.artist, &s.artist);
        let time = if s.long > 0.0 { width(&self.time) } else { 0.0 };
        self.sizes.set((width(&self.title).max(width(&self.artist)).max(LEAST), time));
        self.reveal();
        self.changed.set(true);
    }
    /// Un nouveau morceau vient de s'écrire : la bulle est à remesurer.
    pub fn has_changed(&self) -> bool {
        self.changed.replace(false)
    }

    /// Avance de `dt` secondes. `true` : plus rien ne glisse.
    pub fn step(&self, dt: f32) -> bool {
        let h = heard();
        let Some(s) = &h.song else { return true };
        let (mut g, p, now, long) = (self.glide.get(), self.plan.get(), s.now() as f32, s.long as f32);
        let on = |b: bool| if b { 1.0 } else { 0.0 };
        let mut still = true;
        let mut go = |a: &mut f32, b: f32, speed: f32, near: f32| still &= to(a, b, dt, speed, near);
        // Tant que le morceau avance tout seul, ses pas sont plus petits que ces écarts : il les fait sans glisser.
        go(&mut g.at, now, 9.0, 0.4);
        go(&mut g.part, if long > 0.0 { now / long } else { 0.0 }, 9.0, 0.003);
        if let Some(v) = h.volume {
            if g.loud == 0.0 {
                g.volume = v as f32 / 100.0;
            }
            go(&mut g.volume, v as f32 / 100.0, 13.0, 0.002);
        }
        go(&mut g.loud, on(h.volume.is_some()), 11.0, 0.01);
        go(&mut g.line, on(long > 0.0 || h.volume.is_some()), 10.0, 0.01);
        go(&mut g.thick, on(matches!(self.over.get(), Some(Spot::Line(_))) && s.can[3]), 16.0, 0.02);
        go(&mut g.keys, p.keys, 13.0, 0.2);
        go(&mut g.time, p.time.unwrap_or(p.keys + 3.0 * KEY), 13.0, 0.2);
        go(&mut g.pause, on(s.playing), 17.0, 0.01);
        for (i, me) in [Spot::Previous, Spot::Toggle, Spot::Next].into_iter().enumerate() {
            let over = if self.down.get() == Some(me) { 0.26 } else if self.over.get() == Some(me) { 0.13 } else { 0.0 };
            go(&mut g.over[i], if s.can[i] { over } else { 0.0 }, 18.0, 0.004);
            go(&mut g.can[i], if s.can[i] { 1.0 } else { 0.35 }, 12.0, 0.01);
        }
        go(&mut g.fresh, on(!self.leaving.get()), if self.leaving.get() { 24.0 } else { 8.0 }, 0.02);
        self.glide.set(g);
        if self.leaving.get() && g.fresh == 0.0 {
            self.leaving.set(false);
            self.read();
            return false;
        }
        still
    }

    /// Dessine tout là où il en est. `left`, `wide` : la bulle. `seen` : sa transparence.
    pub fn place(&self, left: f32, wide: f32, seen: f32) {
        let _ = self.all.SetMargin(Thickness { Left: left as f64, Top: TOP as f64, Right: 0.0, Bottom: 0.0 });
        let _ = self.all.SetOpacity(seen as f64);
        let _ = self.all.SetVisibility(if seen > 0.0 { Visibility::Visible } else { Visibility::Collapsed });
        let (g, Some(s)) = (self.glide.get(), heard().song) else { return };
        if seen == 0.0 {
            return;
        }
        let part = g.part + (g.volume - g.part) * g.loud;
        let _ = self.line.show(wide, self.high.get(), part, g.thick, 1.0 - 0.25 * g.loud, g.line);
        if s.long > 0.0 {
            write(&self.time, &format!("{} / {}", clock(g.at as f64), clock(s.long)));
        }
        if g.loud > 0.0 {
            write(&self.level, &format!("Volume {:.0} %", g.volume * 100.0));
        }
        // Sans artiste, le titre se met au milieu, et laisse sa place au volume quand il se montre.
        let _ = Canvas::SetTop(&self.title, if s.artist.is_empty() { 13.0 - 8.0 * g.loud as f64 } else { 5.0 });
        let _ = self.artist.SetOpacity((g.fresh * (1.0 - g.loud)) as f64);
        let _ = self.level.SetOpacity(g.loud as f64);
        for e in [self.picture.cast::<UIElement>(), self.note.cast(), self.title.cast()].into_iter().flatten() {
            let _ = e.SetOpacity(g.fresh as f64);
        }
        let _ = Canvas::SetLeft(&self.time, g.time as f64);
        for (i, b) in self.buttons.iter().enumerate() {
            b.show(g.keys + KEY * i as f32 + 1.0, if i == 1 { g.pause } else { 0.0 }, g.can[i], g.over[i]);
        }
    }

    fn draw(&self, picture: &[u8]) -> Result<()> {
        if picture.is_empty() {
            self.note.SetVisibility(Visibility::Visible)?;
            return self.picture.SetFill(&white(0.10)?);
        }
        let b = WriteableBitmap::CreateInstanceWithDimensions(SIDE as i32, SIDE as i32)?;
        let to = b.PixelBuffer()?;
        if to.Capacity()? as usize >= picture.len() {
            unsafe {
                let at = to.cast::<IBufferByteAccess>()?.Buffer()?;
                std::ptr::copy_nonoverlapping(picture.as_ptr(), at, picture.len());
            }
        }
        b.Invalidate()?;
        let ink = ImageBrush::new()?;
        ink.SetImageSource(&b)?;
        ink.SetStretch(Stretch::UniformToFill)?;
        self.note.SetVisibility(Visibility::Collapsed)?;
        self.picture.SetFill(&ink)
    }

    /// Ses trois tailles possibles, de la plus complète à la plus petite. `None` : rien à montrer.
    pub fn wants(&self) -> Option<[f32; 3]> {
        let (text, time) = self.sizes.get();
        heard().song.filter(|s| s.shown).map(|_| [0, 1, 2].map(|t| plan::plan(text, time, t).wide))
    }

    /// Montre les textes qui ont leur place.
    fn reveal(&self) {
        let p = self.plan.get();
        for (e, at) in [(&self.title, p.text), (&self.artist, p.text), (&self.level, p.text), (&self.time, p.time)] {
            let _ = e.SetVisibility(if at.is_some() { Visibility::Visible } else { Visibility::Collapsed });
        }
        for e in [&self.title, &self.artist, &self.level] {
            let _ = Canvas::SetLeft(e, p.text.unwrap_or(0.0) as f64);
        }
    }

    /// Range tout pour cette taille-là.
    pub fn arrange(&self, tight: usize, high: f32) {
        let (text, time) = self.sizes.get();
        let p = plan::plan(text, time, tight);
        if p == self.plan.get() && high == self.high.get() {
            return;
        }
        self.plan.set(p);
        self.high.set(high);
        self.reveal();
        let _ = self.all.SetWidth(p.wide as f64);
        let _ = self.all.SetHeight(high as f64);
    }

    fn under(&self, e: &PointerRoutedEventArgs) -> Option<Spot> {
        let p = e.GetCurrentPoint(&self.all).and_then(|p| p.Position()).ok()?;
        plan::spot(&self.plan.get(), self.high.get(), p.X, p.Y)
    }
    fn hover(&self, s: Option<Spot>) {
        // Seul le genre compte : sur la ligne, la place exacte change à chaque point.
        let line = |s: Option<Spot>| if let Some(Spot::Line(_)) = s { Some(Spot::Line(0.0)) } else { s };
        self.over.set(line(s));
    }
    fn press(&self, e: &PointerRoutedEventArgs) {
        // Le clic droit reste celui de Windows.
        if !e.GetCurrentPoint(&self.all).and_then(|p| p.Properties()?.IsLeftButtonPressed()).unwrap_or(false) {
            return;
        }
        self.down.set(self.under(e));
        let _ = e.SetHandled(true);
    }
    fn release(&self, e: &PointerRoutedEventArgs) {
        let Some(d) = self.down.replace(None) else { return };
        let _ = e.SetHandled(true);
        if let (Some(at), Some(s)) = (self.under(e), heard().song) {
            match (d, at) {
                (Spot::Previous, Spot::Previous) if s.can[0] => tell(1, 0),
                (Spot::Toggle, Spot::Toggle) if s.can[1] => {
                    // Le dessin change tout de suite ; GlassDesk le corrigera si le lecteur n'a pas suivi.
                    hear(|h| h.song = Some(Rc::new(Song { playing: !s.playing, at: s.now(), since: Instant::now(), ..(*s).clone() })));
                    tell(2, 0);
                }
                (Spot::Next, Spot::Next) if s.can[2] => tell(3, 0),
                (Spot::Cover, Spot::Cover) => {
                    hear(|h| h.opened = Some(Instant::now()));
                    tell(4, 0);
                }
                (Spot::Line(_), Spot::Line(p)) if s.can[3] && s.long > 0.0 => {
                    let at = s.long * p as f64;
                    hear(|h| h.song = Some(Rc::new(Song { at, since: Instant::now(), ..(*s).clone() })));
                    tell(6, (at * 1000.0) as isize);
                }
                _ => {}
            }
        }
    }
}

/// Rapporte un geste à GlassDesk. 1 : précédent, 2 : pause, 3 : suivant, 4 : ouvrir, 5 : molette, 6 : avancer jusque-là.
fn tell(what: usize, value: isize) {
    unsafe {
        // C'est l'explorateur qui a reçu le clic : lui seul peut laisser une autre fenêtre passer devant.
        let _ = AllowSetForegroundWindow(crate::state().owner);
        let _ = PostMessageW(Some(HWND(heard().teller as *mut _)), PLAYER, WPARAM(what), LPARAM(value));
    }
}

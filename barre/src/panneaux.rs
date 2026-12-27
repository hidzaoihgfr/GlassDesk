//! Les notifications, le panneau de l'heure, et celui du son et du Wi-Fi. D'autres programmes de Windows les dessinent :
//! « ShellExperienceHost », et « ShellHost » pour le dernier. Comme pour la barre, Windows annonce chaque morceau : quelques fonds
//! deviennent du verre, et tout le reste, ce qui est écrit compris, n'est ni lu ni touché. Éteint, ou si GlassDesk s'arrête, chaque
//! morceau redevient comme Windows l'avait fait.
use crate::liens::*;
use crate::verre::{is_vivid, rim, Blur, Glass, Ink};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, Ordering::{Relaxed, SeqCst}};
use std::sync::OnceLock;
use windows_core::{implement, w, IInspectable, Interface, Result, BSTR, PCWSTR};

/// Est-on dans l'un de ces programmes, ou dans l'explorateur ?
pub fn is_here() -> bool {
    static HERE: OnceLock<bool> = OnceLock::new();
    *HERE.get_or_init(|| std::env::current_exe().is_ok_and(|p| p.file_name().is_some_and(|n| ["ShellExperienceHost.exe", "ShellHost.exe"].iter().any(|h| n.eq_ignore_ascii_case(h)))))
}

/// Fenêtre invisible qui reçoit les réglages. Son nom change avec ce que cette bibliothèque sait faire. Le même est écrit dans
/// `src/win/panneaux.rs`.
#[cfg(not(feature = "suivante"))]
const CLASS: PCWSTR = w!("GlassDeskPanneaux3");
#[cfg(feature = "suivante")]
const CLASS: PCWSTR = w!("GlassDeskPanneaux4");
/// Ce qui est allumé, puis de quoi surveiller GlassDesk.
const SET: u32 = WM_APP + 1;
/// Ce GlassDesk vient de se fermer.
const GONE: u32 = WM_APP + 2;
/// Une version plus récente de cette bibliothèque va prendre la place.
const LEAVE: u32 = WM_APP + 3;
#[cfg(feature = "essai")]
const DUMP: u32 = WM_APP + 30;

/// Une erreur chez nous ne doit jamais emporter ce programme de Windows : au pire, il manque un peu de verre.
fn safely(what: impl FnOnce()) {
    let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(what));
}

/// Ce qui est allumé : les notifications et le panneau de l'heure (1), celui du son et du Wi-Fi (2).
static ON: AtomicU8 = AtomicU8::new(0);
const TOASTS: u8 = 1;
const QUICK: u8 = 2;
/// Le GlassDesk surveillé. 0 : aucun.
static OWNER: AtomicIsize = AtomicIsize::new(0);
/// En a-t-on déjà surveillé un ?
static WATCHED: AtomicBool = AtomicBool::new(false);
/// Ce qui est allumé, tant qu'un GlassDesk est là. Windows garde parfois une demande d'entrée jusqu'à ce que ce programme soit prêt :
/// celui qui l'avait faite a pu s'en aller entre-temps, avant même le premier morceau.
fn on() -> u8 {
    if WATCHED.load(SeqCst) && OWNER.load(SeqCst) == 0 {
        0
    } else {
        ON.load(Relaxed)
    }
}

/// L'arrondi du verre, celui des notifications rangées dessus, et celui des boutons.
const ROUND: f64 = 14.0;
const TILE: f64 = 10.0;
const BUTTON: f64 = 8.0;
/// Là où les deux moitiés d'un bouton se touchent : l'arrondi, et l'espace.
const INNER: f64 = 3.0;
const GAP: f64 = 2.0;

/// Certains grands boutons, comme ceux du Wi-Fi et du Bluetooth, sont en deux moitiés : l'une allume, l'autre ouvre la liste.
#[derive(Clone, Copy, PartialEq, Default)]
enum Side {
    #[default]
    Whole,
    Left,
    Right,
}
impl Side {
    /// D'après les coins que Windows lui donne : droits là où elles se touchent.
    fn of(c: CornerRadius) -> Side {
        match (c.TopLeft + c.BottomLeft > 0.0, c.TopRight + c.BottomRight > 0.0) {
            (true, false) => Side::Left,
            (false, true) => Side::Right,
            _ => Side::Whole,
        }
    }
    fn corners(self, r: f64) -> CornerRadius {
        let (a, b) = match self {
            Side::Whole => (r, r),
            Side::Left => (r, INNER),
            Side::Right => (INNER, r),
        };
        CornerRadius { TopLeft: a, TopRight: b, BottomRight: b, BottomLeft: a }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    /// Le fond d'une notification qui arrive, de la liste ou du calendrier.
    Glass,
    /// Celui d'une notification rangée dans la liste : un verre plus clair, posé sur l'autre.
    Tile,
    /// Un fond opaque, posé par-dessus : il s'efface.
    Clear,
    /// Un grand bouton du panneau du son et du Wi-Fi : comme les autres, et blanc plutôt que bleu quand il est allumé.
    Toggle,
    /// Ce que Windows colore, comme le curseur du volume : en blanc.
    Tint,
    /// L'interrupteur en haut des pages Wi-Fi et Bluetooth. Quand une bibliothèque écoute, Windows oublie de lui donner son style la
    /// première fois, et le place de travers.
    Switch,
    /// Un bouton : ses coins et son liseré, comme le reste. Ses couleurs quand on le survole restent celles de Windows.
    Button,
    /// Ce qui est posé sur une notification, une image tout en haut par exemple : le même arrondi qu'elle.
    Round,
    /// Le calendrier : le jour d'aujourd'hui en blanc, au lieu de la couleur choisie dans Windows.
    Days,
    /// Ce qui entoure une notification qui arrive, ses textes compris : toujours sombre, même si Windows est en clair.
    Dark,
}
/// Ce qu'on fait de ce morceau, et quel réglage l'allume.
fn kind(name: &BSTR) -> Option<(Kind, u8)> {
    // Appelé pour chaque élément : les noms sont comparés sans être copiés.
    let is = |t: &&str| name.len() == t.len() && name.iter().zip(t.bytes()).all(|(a, b)| *a == b as u16);
    const NAMES: &[(Kind, u8, &[&str])] = &[
        (Kind::Glass, TOASTS, &["ToastBackgroundBorder", "ToastBackgroundBorder2", "NotificationCenterGrid", "CalendarCenterGrid"]),
        (Kind::Tile, TOASTS, &["ItemOpaquePlating"]),
        (Kind::Round, TOASTS, &["ToastGrid", "UrgentToastContentCollapsedGrid"]),
        (Kind::Days, TOASTS, &["CalendarControl"]),
        (Kind::Dark, TOASTS, &["RevealGrid", "RevealGrid2"]),
        (Kind::Button, TOASTS, &["VerbButton", "ClearAll", "DoNotDisturbButton", "SeeMoreLessButton", "ExpandCollapseButton", "DecreaseTimeButton", "IncreaseTimeButton", "StartButton", "StopButton"]),
        (Kind::Clear, TOASTS, &["CalendarHeaderMinimizedOverlay", "CalendarControlScrollViewer", "FocusGrid"]),
        (Kind::Glass, QUICK, &["ControlCenterRegion", "MediaTransportControlsRegion"]),
        (Kind::Round, QUICK, &["L2Frame"]),
        (Kind::Toggle, QUICK, &["ToggleButton", "SplitL2Button"]),
        (Kind::Button, QUICK, &["VolumeL2Button", "FooterButton", "BackButton"]),
        (Kind::Tint, QUICK, &["HorizontalDecreaseRect", "SliderInnerThumb"]),
        (Kind::Switch, QUICK, &["HeaderToggleSwitch"]),
    ];
    NAMES.iter().find(|n| n.2.iter().any(is)).map(|n| (n.0, n.1))
}

/// Un morceau, avec ce qu'il faudra rendre à Windows.
struct Piece {
    key: u64,
    kind: Kind,
    /// Le réglage qui l'allume.
    part: u8,
    what: DependencyObject,
    /// Chaque chose changée, et ce que c'était. `None` : Windows n'avait rien mis lui-même.
    was: RefCell<Vec<(DependencyProperty, Option<IInspectable>)>>,
    pane: RefCell<Option<Pane>>,
    /// Le fond et l'arrondi voulus, et de quoi savoir quand Windows remet les siens, ou change la taille.
    ink: RefCell<Option<Brush>>,
    curve: Cell<Option<f64>>,
    /// Un bouton entier, ou l'une de ses deux moitiés.
    side: Cell<Side>,
    spies: RefCell<Vec<(DependencyObject, DependencyProperty, i64)>>,
    sized: Cell<Option<i64>>,
    on: Cell<bool>,
}
impl Piece {
    fn new(key: u64, kind: Kind, part: u8, what: DependencyObject) -> Piece {
        Piece { key, kind, part, what, was: RefCell::default(), pane: RefCell::default(), ink: RefCell::default(), curve: Cell::new(None), side: Cell::default(), spies: RefCell::default(), sized: Cell::new(None), on: Cell::new(false) }
    }
    /// Où cet élément range son fond.
    fn ground(&self) -> Result<DependencyProperty> {
        if self.what.cast::<Border>().is_ok() {
            Border::BackgroundProperty()
        } else if self.what.cast::<Panel>().is_ok() {
            Panel::BackgroundProperty()
        } else {
            Control::BackgroundProperty()
        }
    }
    /// Pose ce fond, et guette : Windows remet parfois le sien.
    fn paint(&self, ink: Brush) -> Result<()> {
        let p = self.ground()?;
        self.keep(p.clone())?;
        if let Ok(mut i) = self.ink.try_borrow_mut() {
            *i = Some(ink.clone());
        }
        self.what.SetValue(&p, &ink)?;
        self.watch(&self.what, p)
    }
    /// Prévient `tend` quand ceci change.
    fn watch(&self, on: &DependencyObject, p: DependencyProperty) -> Result<()> {
        let key = self.key;
        let back = DependencyPropertyChangedCallback::new(move |_, _| {
            tend(key);
            Ok(())
        });
        let spy = on.RegisterPropertyChangedCallback(&p, &back)?;
        if let Ok(mut s) = self.spies.try_borrow_mut() {
            s.push((on.clone(), p, spy));
        }
        Ok(())
    }
    /// Où cet élément range l'arrondi de ses coins, et ce que c'est en ce moment.
    fn bent(&self) -> Result<(DependencyProperty, CornerRadius)> {
        if let Ok(b) = self.what.cast::<Border>() {
            Ok((Border::CornerRadiusProperty()?, b.CornerRadius()?))
        } else if let Ok(g) = self.what.cast::<Grid>() {
            Ok((Grid::CornerRadiusProperty()?, g.CornerRadius()?))
        } else {
            Ok((Control::CornerRadiusProperty()?, self.what.cast::<Control>()?.CornerRadius()?))
        }
    }
    /// Arrondit ses coins. Windows refait parfois les siens, en rangeant une notification parmi les autres.
    fn bend(&self) -> Result<()> {
        let Some(r) = self.curve.get() else { return Ok(()) };
        // Un grand bouton pas encore posé n'a pas forcément tous ses réglages : sa taille, en arrivant, préviendra.
        if self.kind == Kind::Toggle && self.what.cast::<FrameworkElement>()?.ActualWidth()? == 0.0 {
            return Ok(());
        }
        let (p, now) = self.bent()?;
        if now == self.side.get().corners(r) {
            return Ok(());
        }
        // Ce sont ceux de Windows : ils disent aussi si ce bouton est une moitié.
        let side = if self.kind == Kind::Toggle { Side::of(now) } else { Side::Whole };
        self.part(self.side.replace(side), side)?;
        let r = side.corners(r);
        if now == r {
            return Ok(());
        }
        self.note(p)?;
        if let Ok(b) = self.what.cast::<Border>() {
            b.SetCornerRadius(r)
        } else if let Ok(g) = self.what.cast::<Grid>() {
            g.SetCornerRadius(r)
        } else {
            self.what.cast::<Control>()?.SetCornerRadius(r)
        }
    }
    /// Un mince espace entre les deux moitiés : allumées, blanches toutes les deux, on n'en verrait plus qu'une.
    fn part(&self, old: Side, new: Side) -> Result<()> {
        let by = match (old == Side::Right, new == Side::Right) {
            (false, true) => GAP,
            (true, false) => -GAP,
            _ => return Ok(()),
        };
        self.keep(FrameworkElement::MarginProperty()?)?;
        let f: FrameworkElement = self.what.cast()?;
        let m = f.Margin()?;
        f.SetMargin(Thickness { Left: m.Left + by, ..m })
    }
    /// Windows vient peut-être de toucher à ce morceau.
    fn tend(&self) -> Result<()> {
        if !self.on.get() {
            return Ok(());
        }
        self.bend()?;
        if matches!(self.kind, Kind::Toggle | Kind::Tint) {
            return self.whiten();
        }
        let p = self.ground()?;
        if self.kind == Kind::Glass {
            // Un flou de Windows, quelle que soit la façon dont il l'a mis là : il est réglé sur place. Autre chose : le nôtre.
            if let Ok(b) = self.what.GetValue(&p).and_then(|v| v.cast::<AcrylicBrush>()) {
                return adopt(b);
            }
            let b = AcrylicBrush::new()?;
            b.SetBackgroundSource(AcrylicBackgroundSource::Backdrop)?;
            adopt(b.clone())?;
            self.keep(p.clone())?;
            return self.what.SetValue(&p, &b);
        }
        // C'est ce fond-là qu'il faudra lui rendre, et le nôtre revient aussitôt.
        let Some(ink) = self.ink.try_borrow().ok().and_then(|i| i.clone()) else { return Ok(()) };
        let now = self.what.ReadLocalValue(&p)?;
        if now.cast::<Brush>().is_ok_and(|b| b == ink) {
            return Ok(());
        }
        self.note(p.clone())?;
        self.what.SetValue(&p, &ink)
    }
    /// Là où Windows pose sa couleur : le trait du curseur lui-même, ou l'intérieur du bouton.
    fn hue(&self) -> Result<(DependencyObject, DependencyProperty)> {
        if self.kind == Kind::Tint {
            return Ok((self.what.clone(), Shape::FillProperty()?));
        }
        Ok((VisualTreeHelper::GetChild(&self.what, 0)?, ContentPresenter::BackgroundProperty()?))
    }
    /// Une couleur vive y passe en blanc, sur place : tout ce que Windows colore ainsi dans ce panneau suit.
    fn whiten(&self) -> Result<()> {
        let (on, p) = self.hue()?;
        // Guetté dès qu'il est là, une seule fois.
        if !self.spies.try_borrow().is_ok_and(|s| s.iter().any(|s| s.0 == on && s.1 == p)) {
            self.watch(&on, p.clone())?;
        }
        if let Ok(b) = on.GetValue(&p).and_then(|v| v.cast::<SolidColorBrush>()) {
            if is_vivid(b.Color()?) {
                return tint(b);
            }
        }
        Ok(())
    }
    /// Son style à lui, que Windows vient d'oublier.
    fn straighten(&self) -> Result<()> {
        let all: windows_collections::IMap<IInspectable, IInspectable> = Application::Current()?.Resources()?.cast()?;
        let style: Style = all.Lookup(&PropertyValue::CreateString(&"DefaultToggleSwitchStyle".into())?)?.cast()?;
        self.what.cast::<FrameworkElement>()?.SetStyle(&style)
    }
    /// Retient ce que Windows y met maintenant : c'est cela qu'il faudra lui rendre.
    fn note(&self, p: DependencyProperty) -> Result<()> {
        let now = self.what.ReadLocalValue(&p)?;
        let now = (now != DependencyProperty::UnsetValue()?).then_some(now);
        if let Ok(mut w) = self.was.try_borrow_mut() {
            match w.iter_mut().find(|(q, _)| *q == p) {
                Some(old) => old.1 = now,
                None => w.push((p, now)),
            }
        }
        Ok(())
    }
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
        if self.kind == Kind::Round {
            return self.shape(ROUND);
        }
        if self.kind == Kind::Days {
            type C = CalendarView;
            let ring = [C::SelectedBorderBrushProperty()?, C::SelectedHoverBorderBrushProperty()?, C::SelectedPressedBorderBrushProperty()?];
            let round = [(C::TodayBackgroundProperty()?, 0.92), (C::TodayHoverBackgroundProperty()?, 1.0), (C::TodayPressedBackgroundProperty()?, 0.75)];
            for (p, a) in round.into_iter().chain(ring.map(|p| (p, 0.6))) {
                self.keep(p.clone())?;
                self.what.SetValue(&p, &white(a)?)?;
            }
            let p = C::TodayForegroundProperty()?;
            self.keep(p.clone())?;
            return self.what.SetValue(&p, &SolidColorBrush::CreateInstanceWithColor(Color { A: 255, R: 12, G: 12, B: 12 })?);
        }
        if matches!(self.kind, Kind::Glass | Kind::Toggle | Kind::Tint) {
            // Son intérieur n'est pas toujours déjà là : sa taille change quand il arrive.
            let key = self.key;
            let sized = SizeChangedEventHandler::new(move |_, _| {
                tend(key);
                Ok(())
            });
            self.sized.set(Some(self.what.cast::<FrameworkElement>()?.SizeChanged(&sized)?));
        }
        match self.kind {
            Kind::Glass => {
                self.tend()?;
                self.watch(&self.what, self.ground()?)?;
            }
            Kind::Toggle | Kind::Tint => {
                let _ = self.whiten();
            }
            Kind::Tile => self.paint(white(0.075)?.cast()?)?,
            Kind::Clear => self.paint(white(0.0)?.cast()?)?,
            _ => {}
        }
        let (r, edge) = match self.kind {
            Kind::Glass => (ROUND, white(0.0)?.cast()?),
            Kind::Tile => (TILE, rim(0.55)?),
            Kind::Button => (BUTTON, rim(0.60)?),
            Kind::Toggle => (TILE, rim(0.60)?),
            _ => return Ok(()),
        };
        let line = if self.what.cast::<Border>().is_ok() {
            Border::BorderBrushProperty()?
        } else if self.what.cast::<Grid>().is_ok() {
            Grid::BorderBrushProperty()?
        } else {
            Control::BorderBrushProperty()?
        };
        self.keep(line.clone())?;
        self.what.SetValue(&line, &edge)?;
        self.shape(r)?;
        if self.kind == Kind::Glass {
            let new = Pane::new(&self.what)?;
            if let Ok(mut p) = self.pane.try_borrow_mut() {
                *p = Some(new);
            }
        }
        Ok(())
    }
    fn shape(&self, r: f64) -> Result<()> {
        self.curve.set(Some(r));
        self.bend()?;
        self.watch(&self.what, self.bent()?.0)
    }
    fn undress(&self) {
        if !self.on.replace(false) {
            return;
        }
        let spies = self.spies.try_borrow_mut().map(|mut s| std::mem::take(&mut *s)).unwrap_or_default();
        for (on, p, spy) in spies {
            let _ = on.UnregisterPropertyChangedCallback(&p, spy);
        }
        self.curve.set(None);
        self.side.set(Side::Whole);
        if let (Some(s), Ok(f)) = (self.sized.take(), self.what.cast::<FrameworkElement>()) {
            let _ = f.RemoveSizeChanged(s);
        }
        let _ink = self.ink.try_borrow_mut().ok().and_then(|mut i| i.take());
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
    fn set(&self, all: u8) {
        let on = all & self.part != 0;
        if self.kind == Kind::Switch {
            // C'est notre présence qui le dérange, allumé ou non.
            let _ = self.straighten();
        } else if !on {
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
        // Le flou est déjà sombre : une teinte légère suffit.
        let glass = Glass::new(&ElementCompositionPreview::GetElementVisual(&host)?.Compositor()?, ROUND as f32, 1.35, 0.2)?;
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
                    let _ = crate::verre::light_up(&halo, lit);
                }
                Ok(())
            })
        };
        let hooks = [over.PointerEntered(&mouse(Some(true)))?, over.PointerExited(&mouse(Some(false)))?, over.PointerMoved(&mouse(None))?];
        Ok(Pane { _glass: glass, host, room, over, hooks })
    }
    fn end(&self) {
        let _ = self.over.RemovePointerEntered(self.hooks[0]);
        let _ = self.over.RemovePointerExited(self.hooks[1]);
        let _ = self.over.RemovePointerMoved(self.hooks[2]);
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
    /// Les flous de Windows réglés sur place. Plusieurs plaques peuvent se partager le même.
    blurs: Vec<Blur>,
    /// Ses couleurs passées en blanc, pareil.
    inks: Vec<(u8, Ink)>,
}
// Jamais libéré à la fin du fil : à ce moment-là, l'affichage de Windows n'est déjà plus là pour reprendre ses objets.
thread_local!(static HERE: RefCell<ManuallyDrop<Here>> = RefCell::default());

#[implement(IVisualTreeServiceCallback2)]
pub struct Watcher {
    pub tools: IXamlDiagnostics,
}
impl Watcher_Impl {
    fn find(&self, e: &VisualElement) -> Result<DependencyObject> {
        unsafe { self.tools.GetIInspectableFromHandle(e.Handle) }.and_then(|i: IInspectable| i.cast())
    }
    fn seen(&self, e: &VisualElement, gone: bool) {
        // Dès le premier morceau, quel qu'il soit : GlassDesk sait ainsi que cette bibliothèque est entrée.
        window();
        let Some((kind, part)) = kind(&e.Name) else { return };
        if gone {
            // Lâché hors de l'emprunt : cela peut rappeler cette bibliothèque.
            let _old = HERE.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.pieces.remove(&e.Handle)));
            return;
        }
        // Windows annonce parfois deux fois le même morceau, ou le déplace.
        if let Some(p) = HERE.with(|h| h.try_borrow().ok().and_then(|h| h.pieces.get(&e.Handle).cloned())) {
            return p.set(on());
        }
        let Ok(what) = self.find(e) else { return };
        let p = Rc::new(Piece::new(e.Handle, kind, part, what));
        let _old = HERE.with(|h| h.try_borrow_mut().ok().and_then(|mut h| h.pieces.insert(e.Handle, p.clone())));
        p.set(on());
    }
}
impl IVisualTreeServiceCallback_Impl for Watcher_Impl {
    fn OnVisualTreeChange(&self, _: &ParentChildRelation, e: &VisualElement, how: VisualMutationType) -> Result<()> {
        if !crate::LEFT.load(Relaxed) {
            safely(|| self.seen(e, how == Remove));
        }
        crate::free_texts(e);
        Ok(())
    }
}
impl IVisualTreeServiceCallback2_Impl for Watcher_Impl {
    fn OnElementStateChanged(&self, _: u64, _: VisualElementState, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
}

/// Le premier réglage, reçu au chargement : ce qui est allumé, et de quoi surveiller GlassDesk.
pub fn begin(first: &[isize]) {
    let owner = first.get(1).copied().unwrap_or(0);
    // Une demande restée en attente, d'un GlassDesk déjà parti : elle ne dit plus rien, un autre a pu le remplacer.
    if owner != 0 && unsafe { WaitForSingleObject(HANDLE(owner as *mut _), 0) } == WAIT_OBJECT_0 {
        WATCHED.store(true, SeqCst);
        return;
    }
    ON.store(first.first().map_or(0, |o| *o as u8), Relaxed);
    watch(owner);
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
        // Un GlassDesk plus récent a pu prendre le relais. Sinon, plus personne : Windows redonnera peut-être ce même numéro au suivant.
        if OWNER.compare_exchange(at as isize, 0, SeqCst, SeqCst).is_ok() {
            tell_all(GONE, 0, 0);
        }
        // Jamais refermé : si ce programme dormait, un dernier réglage de ce GlassDesk attend peut-être encore, et le nommera. Ces
        // programmes de Windows s'arrêtent net dès qu'on leur parle d'un objet refermé. Il ne pèse rien.
    }
    if owner == 0 || OWNER.swap(owner, SeqCst) == owner {
        return;
    }
    WATCHED.store(true, SeqCst);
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
fn pieces() -> Vec<Rc<Piece>> {
    HERE.with(|h| h.try_borrow().map(|h| h.pieces.values().cloned().collect()).unwrap_or_default())
}
/// Windows vient de toucher à ce morceau.
fn tend(key: u64) {
    safely(|| {
        let p = HERE.with(|h| h.try_borrow().ok().and_then(|h| h.pieces.get(&key).cloned()));
        if let Some(p) = p {
            let _ = p.tend();
        }
    });
}
/// Passe cette couleur de Windows en blanc, si ce n'est pas déjà fait.
fn tint(b: SolidColorBrush) -> Result<()> {
    if HERE.with(|h| h.try_borrow().is_ok_and(|h| h.inks.iter().any(|x| x.1.brush == b))) {
        return Ok(());
    }
    let new = Ink::adopt(b)?;
    HERE.with(|h| {
        if let Ok(mut h) = h.try_borrow_mut() {
            h.inks.push((QUICK, new));
        }
    });
    Ok(())
}
/// Règle ce flou de Windows comme du verre, s'il ne l'est pas déjà.
fn adopt(b: AcrylicBrush) -> Result<()> {
    if HERE.with(|h| h.try_borrow().is_ok_and(|h| h.blurs.iter().any(|x| x.brush == b))) {
        return Ok(());
    }
    let new = Blur::adopt(b.clone())?;
    HERE.with(|h| {
        if let Ok(mut h) = h.try_borrow_mut() {
            h.blurs.push(new);
        }
    });
    sort(Some(b));
    Ok(())
}
/// Les flous dont plus aucune plaque ne se sert redeviennent comme avant. `new` : celui qu'une plaque va prendre.
fn sort(new: Option<AcrylicBrush>) {
    let glass = pieces().into_iter().filter(|p| p.kind == Kind::Glass && p.on.get());
    let mut used: Vec<AcrylicBrush> = glass.filter_map(|p| p.what.GetValue(&p.ground().ok()?).ok()?.cast().ok()).collect();
    used.extend(new);
    let old: Vec<Blur> = HERE.with(|h| {
        let Ok(mut h) = h.try_borrow_mut() else { return vec![] };
        let (keep, old) = std::mem::take(&mut h.blurs).into_iter().partition(|x| used.contains(&x.brush));
        h.blurs = keep;
        old
    });
    old.iter().for_each(Blur::give_back);
}
/// Habille tous les morceaux de ce fil, ou les rend à Windows.
fn apply() {
    let on = on();
    pieces().iter().for_each(|p| p.set(on));
    sort(None);
    let inks: Vec<(u8, Ink)> = HERE.with(|h| {
        let Ok(mut h) = h.try_borrow_mut() else { return vec![] };
        let (gone, keep) = std::mem::take(&mut h.inks).into_iter().partition(|i| on & i.0 == 0);
        h.inks = keep;
        gone
    });
    inks.iter().for_each(|i| i.1.give_back());
}

unsafe extern "system" fn on_message(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let known = [SET, GONE, LEAVE].contains(&msg) || cfg!(feature = "essai") && msg == WM_APP + 30;
    if !known {
        return DefWindowProcW(hwnd, msg, wp, lp);
    }
    safely(|| hear(hwnd, msg, wp, lp));
    LRESULT(1)
}
fn hear(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) {
    match msg {
        SET => {
            ON.store(wp.0 as u8, Relaxed);
            watch(lp.0);
            apply();
        }
        GONE if OWNER.load(SeqCst) == 0 => {
            ON.store(0, Relaxed);
            apply();
        }
        GONE => {}
        LEAVE => {
            ON.store(0, Relaxed);
            apply();
            crate::LEFT.store(true, Relaxed);
            crate::unlink();
            let _old = HERE.with(|h| h.try_borrow_mut().map(|mut h| ManuallyDrop::into_inner(std::mem::take(&mut *h))).ok());
            let _ = unsafe { DestroyWindow(hwnd) };
        }
        #[cfg(feature = "essai")]
        DUMP if wp.0 == 0 => dump(),
        #[cfg(feature = "essai")]
        DUMP => rouse(),
        _ => {}
    }
}

// ---------------- Essais : de quoi ces panneaux sont faits ----------------

#[cfg(feature = "essai")]
use crate::ilot::{children, class};
#[cfg(feature = "essai")]
fn dump() {
    use std::io::Write;
    // Les racines : tout en haut, au-dessus des morceaux connus.
    let mut tops: Vec<DependencyObject> = vec![];
    for p in pieces() {
        let mut at = p.what.clone();
        while let Ok(up) = VisualTreeHelper::GetParent(&at) {
            at = up;
        }
        if !tops.contains(&at) {
            tops.push(at);
        }
    }
    let mut t = format!("=== fil {:?}, {} racines, {} morceaux, {} flous\r\n", std::thread::current().id(), tops.len(), pieces().len(), HERE.with(|h| h.borrow().blurs.len()));
    // Ce que Windows avait mis.
    for p in HERE.with(|h| h.borrow().pieces.values().cloned().collect::<Vec<_>>()) {
        let name = p.what.cast::<FrameworkElement>().and_then(|f| f.Name()).map(|n| n.to_string()).unwrap_or_default();
        for (q, old) in p.was.borrow().iter() {
            if let Some(b) = old.as_ref().and_then(|o| o.cast::<Brush>().ok()) {
                let which = if p.ground().is_ok_and(|g| g == *q) { "fond" } else { "autre" };
                t += &format!("avant {name} {which} {}\r\n", paint(Ok(b)));
            }
        }
    }
    for d in &tops {
        if let Ok(u) = d.cast::<UIElement>() {
            tree(d, &u, 0, &mut t);
        }
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).open("C:\\Users\\Public\\glassdesk-panneaux.txt") {
        let _ = f.write_all(t.as_bytes());
    }
}
/// Ces machines n'ont ni son ni Wi-Fi : le curseur du volume se réveille quand même, et un interrupteur comme celui de la page Wi-Fi
/// se montre à côté, avec le style que Windows lui oublie.
#[cfg(feature = "essai")]
fn rouse() {
    use std::io::Write;
    thread_local!(static EXTRA: RefCell<Vec<(Panel, UIElement)>> = RefCell::default());
    let mut t = String::new();
    // Au deuxième appel, ce qui a été ajouté s'en va.
    let old = EXTRA.take();
    if !old.is_empty() {
        for (on, e) in old {
            let mut at = 0;
            if let Ok(all) = on.Children() {
                if all.IndexOf(&e, &mut at).unwrap_or(false) {
                    let _ = all.RemoveAt(at);
                }
            }
        }
        let gone: Vec<_> = HERE.with(|h| (0..4).filter_map(|n| h.borrow_mut().pieces.remove(&(u64::MAX - n))).collect());
        gone.iter().for_each(|p| p.undress());
        return;
    }
    for p in pieces().iter().filter(|p| p.kind == Kind::Tint) {
        let (mut at, mut slider) = (p.what.clone(), None);
        // Ses parents aussi : l'un d'eux l'éteint.
        while let Ok(up) = VisualTreeHelper::GetParent(&at) {
            let _ = up.cast::<Control>().and_then(|c| c.SetIsEnabled(true));
            slider = slider.or(up.cast::<RangeBase>().ok());
            at = up;
        }
        let done = slider.map(|r| r.cast::<DependencyObject>().and_then(|d| d.SetValue(&RangeBase::ValueProperty()?, &PropertyValue::CreateDouble(62.0)?)));
        t += &format!("curseur réveillé : {done:?}\r\n");
    }
    // À la place du curseur, dans sa case.
    let show = || -> Result<String> {
        let Some(p) = pieces().into_iter().find(|p| p.kind == Kind::Glass && p.what.cast::<FrameworkElement>().and_then(|f| f.Name()).is_ok_and(|n| n == "ControlCenterRegion")) else { return Ok("aucune plaque".into()) };
        let s = ToggleSwitch::new()?;
        s.SetIsOn(true)?;
        let d: DependencyObject = s.cast()?;
        let new = Piece::new(0, Kind::Switch, QUICK, d);
        let styled = new.straighten();
        let f: FrameworkElement = s.cast()?;
        f.SetHorizontalAlignment(HorizontalAlignment::Left)?;
        f.SetVerticalAlignment(VerticalAlignment::Bottom)?;
        f.SetMargin(Thickness { Left: 16.0, Top: 0.0, Right: 0.0, Bottom: 8.0 })?;
        p.what.cast::<Panel>()?.Children()?.Append(&s)?;
        EXTRA.with(|e| Ok::<_, windows_core::Error>(e.borrow_mut().push((p.what.cast()?, s.cast()?))))?;
        Ok(format!("style : {styled:?}, présent {}", f.Style().is_ok()))
    };
    t += &format!("interrupteur d'essai : {:?}\r\n", show());
    // Un bouton en deux moitiés, éteint puis allumé, comme ceux du Wi-Fi et du Bluetooth.
    let halves = || -> Result<String> {
        let Some(p) = pieces().into_iter().find(|p| p.kind == Kind::Glass && p.what.cast::<FrameworkElement>().and_then(|f| f.Name()).is_ok_and(|n| n == "ControlCenterRegion")) else { return Ok("aucune plaque".into()) };
        let row = StackPanel::new()?;
        row.SetOrientation(Orientation::Horizontal)?;
        let mut all = vec![];
        // Le vrai style de ses boutons.
        let style = pieces().iter().find(|p| p.kind == Kind::Toggle).and_then(|p| p.what.cast::<FrameworkElement>().ok()?.Style().ok());
        let mut said = format!("style trouvé {}", style.is_some());
        for n in 0..4u64 {
            let (left, lit) = (n % 2 == 0, n >= 2);
            let b = ToggleButton::new()?;
            let (c, f): (Control, FrameworkElement) = (b.cast()?, b.cast()?);
            if let Some(s) = &style {
                said += &format!(", {:?}", f.SetStyle(s));
            }
            c.SetCornerRadius(if left { CornerRadius { TopLeft: 4.0, BottomLeft: 4.0, ..Default::default() } } else { CornerRadius { TopRight: 4.0, BottomRight: 4.0, ..Default::default() } })?;
            f.SetWidth(48.0)?;
            f.SetHeight(34.0)?;
            f.SetMargin(Thickness { Left: if n == 2 { 12.0 } else { 0.0 }, ..Default::default() })?;
            if lit {
                b.cast::<DependencyObject>()?.SetValue(&ToggleButton::IsCheckedProperty()?, &PropertyValue::CreateBoolean(true)?)?;
            }
            row.Children()?.Append(&b)?;
            all.push(b);
        }
        let f: FrameworkElement = row.cast()?;
        f.SetHorizontalAlignment(HorizontalAlignment::Left)?;
        f.SetVerticalAlignment(VerticalAlignment::Bottom)?;
        f.SetMargin(Thickness { Left: 96.0, Top: 0.0, Right: 0.0, Bottom: 6.0 })?;
        p.what.cast::<Panel>()?.Children()?.Append(&row)?;
        EXTRA.with(|e| Ok::<_, windows_core::Error>(e.borrow_mut().push((p.what.cast()?, row.cast()?))))?;
        for (n, b) in all.into_iter().enumerate() {
            let key = u64::MAX - n as u64;
            let new = Rc::new(Piece::new(key, Kind::Toggle, QUICK, b.cast()?));
            HERE.with(|h| h.borrow_mut().pieces.insert(key, new.clone()));
            new.set(QUICK);
        }
        Ok(said)
    };
    t += &format!("moitiés d'essai : {:?}\r\n", halves());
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
        let t = c.BorderThickness().unwrap_or_default();
        l += &format!(" fond {}{} bord {} {},{},{},{}", paint(c.Background()), round(c.CornerRadius()), paint(c.BorderBrush()), t.Left, t.Top, t.Right, t.Bottom);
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

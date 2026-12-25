//! Le bouton Démarrer. Un calque transparent, posé dessus, reçoit les clics et les confie au menu de GlassDesk.
//! Si personne ne répond, celui de Windows s'ouvre comme d'habitude.
use crate::ilot::{above, below, children, class, missing};
use crate::liens::*;
use std::cell::{Cell, RefCell};
use std::time::Instant;
use windows_core::{w, IInspectable, Interface, Result, PCWSTR};

/// La fenêtre de GlassDesk qui répond toujours, et ce qu'on lui dit. Les mêmes que dans `src/win/touche.rs`.
const GUARD: PCWSTR = w!("GlassDeskTouche");
const START: u32 = WM_APP + 9;
/// Nos propres touches : GlassDesk les laisse passer. La même marque que dans `src/win/touche.rs`.
const MARK: usize = 0x474c4153;

pub struct Door {
    on: Panel,
    frame: FrameworkElement,
    all: Canvas,
    /// Le bouton de Windows, dessous.
    button: RefCell<Option<FrameworkElement>>,
    /// Sa place : bord gauche et largeur.
    at: Cell<(f64, f64)>,
    /// La dernière recherche sans succès : la barre se redessine sans cesse, inutile de tout parcourir à chaque fois.
    missed: Cell<Option<Instant>>,
    layout: i64,
}

thread_local! {
    /// Le bouton droit de la souris est enfoncé.
    static RIGHT: Cell<bool> = const { Cell::new(false) };
    static DOWN: Cell<bool> = const { Cell::new(false) };
}

impl Door {
    /// `fill` : le fond de la barre à laquelle il appartient.
    pub fn new(key: u64, fill: &UIElement) -> Result<Door> {
        let frame: FrameworkElement = above(&above(fill, "Taskbar.TaskbarBackground")?, "Taskbar.TaskbarFrame")?.cast()?;
        let on: Panel = below(&frame.cast()?, "RootGrid", 1).ok_or_else(missing)?.cast()?;
        let all = Canvas::new()?;
        all.SetBackground(&SolidColorBrush::CreateInstanceWithColor(Color { A: 0, R: 255, G: 255, B: 255 })?)?;
        all.SetHorizontalAlignment(HorizontalAlignment::Left)?;
        all.SetWidth(0.0)?;
        let e: UIElement = all.cast()?;
        let look = |how: &'static str| {
            PointerEventHandler::new(move |_, _| {
                // Entré, ou parti en glissant : aucun clic n'est en cours.
                DOWN.set(false);
                crate::with_door(key, |d| d.look(how));
                Ok(())
            })
        };
        e.PointerEntered(&look("PointerOver"))?;
        e.PointerExited(&look("Normal"))?;
        e.PointerPressed(&PointerEventHandler::new(move |s, e| {
            if let (Some(s), Some(e)) = (s.as_ref(), e.as_ref()) {
                e.SetHandled(true)?;
                RIGHT.set(e.GetCurrentPoint(&s.cast::<UIElement>()?)?.Properties()?.IsRightButtonPressed()?);
                DOWN.set(true);
                crate::with_door(key, |d| d.look("Pressed"));
            }
            Ok(())
        }))?;
        e.PointerReleased(&PointerEventHandler::new(move |_, e| {
            if let Some(e) = e.as_ref() {
                e.SetHandled(true)?;
            }
            // Pressé ailleurs puis relâché ici : ce n'est pas un clic.
            if DOWN.replace(false) {
                crate::with_door(key, |d| d.look("PointerOver"));
                tell(if RIGHT.get() { 2 } else { 1 });
            }
            Ok(())
        }))?;
        e.PointerCanceled(&PointerEventHandler::new(|_, _| Ok(DOWN.set(false))))?;
        e.RightTapped(&RightTappedEventHandler::new(|_, e| e.as_ref().map_or(Ok(()), |e| e.SetHandled(true))))?;
        e.ContextRequested(&TypedEventHandler::<UIElement, ContextRequestedEventArgs>::new(|_, e| e.as_ref().map_or(Ok(()), |e| e.SetHandled(true))))?;
        let f: FrameworkElement = all.cast()?;
        Grid::SetColumnSpan(&f, 16)?;
        Grid::SetRowSpan(&f, 16)?;
        on.Children()?.Append(&e)?;
        let layout = frame.LayoutUpdated(&EventHandler::<IInspectable>::new(move |_, _| {
            crate::with_door(key, |d| d.measure());
            Ok(())
        }))?;
        Ok(Door { on, frame, all, button: RefCell::new(None), at: Cell::new((0.0, 0.0)), missed: Cell::new(None), layout })
    }

    /// Où est ce bouton, s'il se voit : bord gauche et largeur. Windows garde parfois d'anciens boutons loin de l'écran.
    fn spot(&self, b: &FrameworkElement) -> Option<(f64, f64)> {
        if !b.IsLoaded().ok()? || b.Visibility().ok()? != Visibility::Visible {
            return None;
        }
        let p = b.TransformToVisual(&self.on).and_then(|t| t.TransformPoint(Point { X: 0.0, Y: 0.0 })).ok()?;
        Some((p.X as f64, b.ActualWidth().ok()?)).filter(|(x, w)| *x >= 0.0 && *w > 8.0)
    }
    /// Le bouton Démarrer de Windows : le seul à porter ce nom, quel que soit son genre, sinon le premier du genre habituel.
    fn find(&self) -> Option<FrameworkElement> {
        let known = self.button.try_borrow().ok().and_then(|b| b.clone());
        if let Some(b) = known.filter(|b| self.spot(b).is_some()) {
            return Some(b);
        }
        if self.missed.get().is_some_and(|m| m.elapsed().as_millis() < 100) {
            return None;
        }
        let list = below(&self.frame.cast().ok()?, "TaskbarFrameRepeater", 2)?;
        let mut all: Vec<(f64, FrameworkElement)> = children(&list.cast().ok()?).into_iter().filter_map(|c| c.cast().ok()).filter_map(|b| self.spot(&b).map(|s| (s.0, b))).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let is_named = |b: &FrameworkElement| AutomationProperties::GetAutomationId(b).is_ok_and(|n| n == "StartButton");
        let is_usual = |b: &FrameworkElement| b.cast().is_ok_and(|b| class(&b) == "Taskbar.ExperienceToggleButton");
        let new = all.iter().find(|(_, b)| is_named(b)).or_else(|| all.iter().find(|(_, b)| is_usual(b))).map(|(_, b)| b.clone());
        self.missed.set(new.is_none().then(Instant::now));
        if let Ok(mut b) = self.button.try_borrow_mut() {
            *b = new.clone();
        }
        new
    }

    /// Reste posé sur le bouton, où que Windows le mette.
    pub fn measure(&self) {
        let (x, w) = self.find().and_then(|b| self.spot(&b)).unwrap_or((0.0, 0.0));
        let old = self.at.get();
        if (old.0 - x).abs() > 0.4 || (old.1 - w).abs() > 0.4 {
            self.at.set((x, w));
            let _ = self.all.SetMargin(Thickness { Left: x, Top: 0.0, Right: 0.0, Bottom: 0.0 });
            let _ = self.all.SetWidth(w);
            #[cfg(feature = "essai")]
            let _ = std::fs::write("C:\\Users\\Public\\glassdesk-bouton.txt", self.describe());
        }
    }

    /// Sous le calque, le bouton ne voit plus la souris : on lui fait prendre l'aspect qu'il aurait.
    fn look(&self, how: &str) {
        let go = || -> Result<()> {
            let b = self.find().ok_or_else(missing)?;
            let inside: FrameworkElement = VisualTreeHelper::GetChild(&b.cast::<DependencyObject>()?, 0)?.cast()?;
            for g in VisualStateManager::GetVisualStateGroups(&inside)? {
                let now = g.CurrentState().and_then(|s| s.Name()).map(|n| n.to_string()).unwrap_or_default();
                if let Some(base) = ["PointerOver", "Pressed", "Normal"].iter().find_map(|e| now.strip_suffix(e)) {
                    VisualStateManager::GoToState(&b.cast::<Control>()?, &windows_core::HSTRING::from(format!("{base}{how}")), true)?;
                }
            }
            Ok(())
        };
        let _ = go();
    }

    pub fn end(&self) {
        self.look("Normal");
        let _ = self.frame.RemoveLayoutUpdated(self.layout);
        let mut at = 0;
        if let (Ok(all), Ok(e)) = (self.on.Children(), self.all.cast::<UIElement>()) {
            if all.IndexOf(&e, &mut at).unwrap_or(false) {
                let _ = all.RemoveAt(at);
            }
        }
    }
}

/// Un clic : 1 pour le gauche, 2 pour le droit.
fn tell(what: usize) {
    unsafe {
        let mut done = 0usize;
        if let Ok(h) = FindWindowExW(Some(HWND_MESSAGE), None, GUARD, PCWSTR::null()) {
            // L'explorateur a reçu le clic : il peut laisser GlassDesk passer devant.
            let _ = AllowSetForegroundWindow(crate::state().owner);
            SendMessageTimeoutW(h, START, WPARAM(what), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 200, Some(&mut done));
        }
        if done != 1 {
            const WIN: u8 = 0x5B;
            let press = |k: u8, up: bool| keybd_event(k, 0, if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) } | if k == WIN { KEYEVENTF_EXTENDEDKEY } else { KEYBD_EVENT_FLAGS(0) }, MARK);
            press(WIN, false);
            if what == 2 {
                press(b'X', false);
                press(b'X', true);
            }
            press(WIN, true);
        }
    }
}

/// Essais : ce que Windows sait montrer du bouton Démarrer.
#[cfg(feature = "essai")]
impl Door {
    pub fn describe(&self) -> String {
        let go = || -> Result<String> {
            let b = self.find().ok_or_else(missing)?;
            let inside: FrameworkElement = VisualTreeHelper::GetChild(&b.cast::<DependencyObject>()?, 0)?.cast()?;
            let mut t = format!("bouton {:?} {:.0}+{:.0}\r\n", AutomationProperties::GetAutomationId(&b)?.to_string(), self.at.get().0, self.at.get().1);
            for g in VisualStateManager::GetVisualStateGroups(&inside)? {
                let names: Vec<String> = g.States()?.into_iter().map(|s| s.Name().map(|n| n.to_string()).unwrap_or_default()).collect();
                t += &format!("{} = {} parmi {}\r\n", g.Name()?, g.CurrentState().and_then(|s| s.Name()).map(|n| n.to_string()).unwrap_or_default(), names.join(" "));
            }
            Ok(t)
        };
        go().unwrap_or_else(|e| format!("rien : {e}"))
    }
}

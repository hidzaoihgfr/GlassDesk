//! Alt + Tab en verre, côté Windows. Deux fenêtres, l'une sur l'autre : dessous, les aperçus vivants, que Windows dessine
//! lui-même ; dessus, le verre, percé là où ils sont.
use super::derriere::{behind, Camera};
use super::peintre::{Canvas, HOLE};
use super::{alttab, clavier, menu, ouvertes, veille};
use crate::bascule::{Bascule, Opened, Step, AROUND};
use crate::polices;
use anyhow::Result;
use eframe::egui::{self, epaint::RectShape, vec2, Color32, ColorImage, Event, Modifiers, PointerButton, Pos2, Rect, TextureOptions, ViewportId};
use parking_lot::Mutex;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, INFINITE, THREAD_PRIORITY_BELOW_NORMAL, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("GlassDeskBascule");
const UNDER: PCWSTR = w!("GlassDeskApercus");
/// Un premier Tab avec Alt (1 : avec Maj), puis chaque pas, Alt relâché, et Échap.
pub const ASK: u32 = WM_APP + 1;
pub const STEP: u32 = WM_APP + 2;
pub const GO: u32 = WM_APP + 3;
pub const QUIT: u32 = WM_APP + 4;
/// Des icônes sont arrivées.
const NEWS: u32 = WM_APP + 5;
const STOP: u32 = WM_APP + 6;
/// Essais : ce fil se fige, comme après une grosse panne, ou tombe, comme sur une erreur imprévue.
#[cfg(feature = "essai")]
pub const FREEZE: u32 = WM_APP + 20;
#[cfg(feature = "essai")]
pub static FALL: AtomicBool = AtomicBool::new(false);

/// Relâché avant, Alt change de fenêtre sans rien montrer.
const DELAY: Duration = Duration::from_millis(60);
const OPENING: Duration = Duration::from_millis(100);
const CLOSING: Duration = Duration::from_millis(90);

/// Les icônes déjà vues, par fenêtre, et la fenêtre du panneau.
static ICONS: LazyLock<Mutex<HashMap<isize, Arc<ColorImage>>>> = LazyLock::new(Mutex::default);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// Essais : où il en est, le temps de chaque ouverture en millisecondes depuis Tab, et le milieu de chaque case à l'écran.
#[cfg(feature = "essai")]
pub static SEEN: Mutex<(String, Vec<f32>, Vec<(i32, i32)>)> = Mutex::new((String::new(), vec![], vec![]));

/// Est-ce le panneau ?
pub fn is_mine(h: HWND) -> bool {
    h.0 as isize == WINDOW.load(Relaxed)
}
fn post(message: u32) {
    let h = WINDOW.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), message, WPARAM(0), LPARAM(0));
        }
    }
}

// ---------------- Ce que Windows dit à la fenêtre ----------------

enum Word {
    /// S'ouvrir, à reculons ou non, et le numéro de la demande.
    Asked(bool, u32),
    Step(Step),
    Go,
    Quit,
    News,
    Stop,
    /// Une autre fenêtre est passée devant celle-ci, ou, ailleurs, devant toutes les autres.
    Away,
    Front(isize),
    Resized,
    /// La souris, en pixels.
    Move(i32, i32),
    Button(bool, i32, i32),
    Gone,
}
thread_local! {
    static INBOX: RefCell<Vec<Word>> = const { RefCell::new(vec![]) };
    static FOLLOWED: Cell<bool> = const { Cell::new(false) };
}
fn put(w: Word) {
    INBOX.with(|i| i.borrow_mut().push(w));
}

unsafe extern "system" fn on_message(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    match m {
        ASK => put(Word::Asked(wp.0 == 1, lp.0 as u32)),
        STEP => put(Word::Step([Step::Next, Step::Back, Step::Back, Step::Next, Step::Up, Step::Down][wp.0.min(5)])),
        GO => put(Word::Go),
        QUIT | WM_CLOSE => put(Word::Quit),
        NEWS => put(Word::News),
        STOP => put(Word::Stop),
        #[cfg(feature = "essai")]
        FREEZE => std::thread::sleep(Duration::from_millis(wp.0 as u64)),
        WM_ACTIVATE if wp.0 as u32 & 0xffff == WA_INACTIVE => put(Word::Away),
        WM_DISPLAYCHANGE => put(Word::Resized),
        WM_DPICHANGED | WM_ERASEBKGND => return LRESULT(1),
        WM_MOUSEMOVE => {
            if !FOLLOWED.replace(true) {
                let mut t = TRACKMOUSEEVENT { cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            put(Word::Move(at.0, at.1));
        }
        WM_MOUSELEAVE => {
            FOLLOWED.set(false);
            put(Word::Gone);
        }
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => put(Word::Button(true, at.0, at.1)),
        WM_LBUTTONUP => put(Word::Button(false, at.0, at.1)),
        // Une touche avec Alt ne doit ni ouvrir de menu, ni faire de bruit : celles qui comptent sont lues ailleurs.
        WM_KEYDOWN | WM_KEYUP | WM_CHAR | WM_SYSKEYUP | WM_SYSCHAR | WM_SYSCOMMAND => {}
        WM_SYSKEYDOWN if wp.0 == VK_F4.0 as usize => put(Word::Quit),
        WM_SYSKEYDOWN => {}
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}
/// Une fenêtre est passée devant. Seul son numéro est retenu, le temps que GlassDesk tourne : c'est l'ordre de la liste.
unsafe extern "system" fn on_front(_: HWINEVENTHOOK, _: u32, h: HWND, _: i32, _: i32, _: u32, _: u32) {
    put(Word::Front(h.0 as isize));
}

/// Les deux fenêtres, tant qu'on les garde.
struct Windows {
    glass: HWND,
    under: HWND,
    front: HWINEVENTHOOK,
}
impl Windows {
    unsafe fn open() -> Result<Windows> {
        let me = GetModuleHandleW(None)?;
        let cursor = LoadCursorW(None, IDC_ARROW)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.into(), lpszClassName: CLASS, hCursor: cursor, ..Default::default() });
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(clavier::plain), hInstance: me.into(), lpszClassName: UNDER, hCursor: cursor, ..Default::default() });
        let make = |class, name, over| CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP, class, name, WS_POPUP, 0, 0, 8, 8, over, None, Some(me.into()), None);
        let under = make(UNDER, w!("Aperçus de GlassDesk"), None)?;
        // Le verre appartient à celle des aperçus : il reste toujours juste au-dessus.
        let glass = make(CLASS, w!("Alt + Tab de GlassDesk"), Some(under)).inspect_err(|_| drop(DestroyWindow(under)))?;
        for (id, with) in [(1, MOD_ALT), (2, MOD_ALT | MOD_SHIFT)] {
            if let Err(e) = RegisterHotKey(Some(glass), id, with, clavier::NOTHING.0 as u32) {
                crate::journal!("Alt + Tab, raccourci : {e}");
            }
        }
        let front = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None, Some(on_front), 0, 0, WINEVENT_OUTOFCONTEXT);
        Ok(Windows { glass, under, front })
    }
}
impl Drop for Windows {
    fn drop(&mut self) {
        WINDOW.store(0, Relaxed);
        alttab::LINE.ready.store(false, Relaxed);
        unsafe {
            let _ = UnhookWinEvent(self.front);
            let _ = DestroyWindow(self.glass);
            let _ = DestroyWindow(self.under);
        }
    }
}

// ---------------- Où il s'ouvre ----------------

/// L'écran de la souris, et combien de pixels y fait un point.
fn screen() -> (RECT, f32) {
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let m = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        (i.rcMonitor, dx as f32 / 96.0)
    }
}
fn cursor() -> POINT {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

/// Un aperçu vivant. Lâché, Windows cesse de le dessiner.
struct View(isize);
impl View {
    fn new(on: HWND, of: HWND) -> Option<View> {
        unsafe { DwmRegisterThumbnail(on, of) }.ok().map(View)
    }
    fn size(&self) -> Option<egui::Vec2> {
        let s = unsafe { DwmQueryThumbnailSourceSize(self.0) }.ok()?;
        (s.cx > 1 && s.cy > 1).then(|| vec2(s.cx as f32, s.cy as f32))
    }
    fn place(&self, r: RECT, shown: f32) {
        let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY, rcDestination: r, opacity: (255.0 * shown).round() as u8, fVisible: true.into(), ..Default::default() };
        let _ = unsafe { DwmUpdateThumbnailProperties(self.0, &p) };
    }
    fn fade(&self, shown: f32) {
        let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_OPACITY, opacity: (255.0 * shown).round() as u8, ..Default::default() };
        let _ = unsafe { DwmUpdateThumbnailProperties(self.0, &p) };
    }
}
impl Drop for View {
    fn drop(&mut self) {
        let _ = unsafe { DwmUnregisterThumbnail(self.0) };
    }
}

// ---------------- Le panneau ----------------

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Hidden,
    /// Tab vient d'être pressé : un appui bref ne montrera rien.
    Waiting(Instant),
    Opening(Instant),
    Open,
    Closing(Instant),
}

struct Panel {
    glass: HWND,
    under: HWND,
    ctx: egui::Context,
    b: Bascule,
    canvas: Option<Canvas>,
    broken: bool,
    phase: Phase,
    /// Sa place à l'écran, et combien de pixels fait un point.
    place: RECT,
    scale: f32,
    views: Vec<Option<View>>,
    shown: f32,
    events: Vec<Event>,
    next: Option<Instant>,
    /// La place est libre pour une nouvelle image.
    slot: bool,
    birth: Instant,
    /// Les fenêtres passées devant, la dernière d'abord.
    recent: Vec<isize>,
    /// Celle qui était devant quand le panneau s'est ouvert.
    before: HWND,
    /// Elle était déjà réduite.
    small: bool,
    /// La souris ne compte qu'une fois bougée : le panneau a pu s'ouvrir sous elle.
    still: Option<POINT>,
    camera: Camera,
    left: Option<Instant>,
    icons: Sender<Vec<isize>>,
    /// Les polices en place : d'autres ont pu s'ajouter, pour un titre.
    fonts: u32,
    _guard: clavier::Guard,
}

impl Panel {
    fn new(w: &Windows, icons: Sender<Vec<isize>>) -> Panel {
        let mut p = Panel {
            glass: w.glass,
            under: w.under,
            ctx: egui::Context::default(),
            b: Bascule::default(),
            canvas: None,
            broken: false,
            phase: Phase::Hidden,
            place: RECT { left: 0, top: 0, right: 640, bottom: 360 },
            scale: 1.0,
            views: vec![],
            shown: 0.0,
            events: vec![],
            next: None,
            slot: false,
            birth: Instant::now(),
            recent: vec![],
            before: HWND::default(),
            small: false,
            still: None,
            camera: Camera::new(),
            left: None,
            icons,
            fonts: 0,
            _guard: clavier::Guard::start(w.glass, alttab::EAR),
        };
        p.build();
        p
    }

    /// Prépare la carte graphique. À refaire quand elle a été perdue, après une mise à jour de son pilote par exemple.
    fn build(&mut self) {
        self.ctx = egui::Context::default();
        self.fonts = polices::version();
        crate::ui::style(&self.ctx);
        self.b = Bascule::default();
        let new = Canvas::new(self.glass, (640, 360));
        // Une seule ligne dans le journal, même si cela dure.
        if let (Err(e), false) = (&new, self.broken) {
            crate::journal!("Alt + Tab : {e:#}");
        }
        self.broken = new.is_err();
        self.canvas = new.ok();
        if self.canvas.is_none() {
            // En attendant qu'elle revienne, Windows garde le sien.
            self.next = Some(Instant::now() + Duration::from_secs(5));
            return;
        }
        // Dessiné une fois sans rien montrer : la première ouverture sera aussi rapide que les autres.
        self.list(false);
        self.settle();
        self.wait(60);
        self.draw_at(1.0);
        self.clear();
        alttab::LINE.ready.store(self.canvas.is_some(), Relaxed);
    }
    fn wait(&self, ms: u32) -> bool {
        self.canvas.as_ref().is_none_or(|c| c.wait(ms))
    }
    fn lost(&mut self, e: anyhow::Error) {
        crate::journal!("Alt + Tab, la carte graphique a été perdue : {e:#}");
        alttab::LINE.ready.store(false, Relaxed);
        self.canvas = None;
        self.vanish();
        self.next = Some(Instant::now());
    }
    fn vanish(&mut self) {
        (self.phase, self.shown) = (Phase::Hidden, 0.0);
        self.views.clear();
        for h in [self.glass, self.under] {
            let _ = unsafe { ShowWindow(h, SW_HIDE) };
        }
        self.left = Some(Instant::now());
    }
    /// Une image vide, prête pour la prochaine ouverture.
    fn clear(&mut self) {
        self.views.clear();
        self.wait(60);
        if let Some(Err(e)) = self.canvas.as_mut().map(|c| c.paint(&[], &Default::default(), 1.0)) {
            self.lost(e);
        }
    }
    fn hide(&mut self) {
        self.next = None;
        self.vanish();
        self.clear();
    }
    fn is_seen(&self) -> bool {
        matches!(self.phase, Phase::Opening(_) | Phase::Open)
    }

    /// Cette fenêtre vient de passer devant toutes les autres.
    fn note(&mut self, h: HWND) {
        if h != self.glass && h != self.under {
            self.recent.retain(|r| *r != h.0 as isize);
            self.recent.insert(0, h.0 as isize);
            self.recent.truncate(80);
        }
    }
    /// Les fenêtres ouvertes, la dernière utilisée d'abord, et celle qu'un Tab choisit.
    fn list(&mut self, back: bool) {
        self.before = unsafe { GetForegroundWindow() };
        self.small = unsafe { IsIconic(self.before) }.as_bool();
        // Windows ne l'a peut-être pas encore annoncée : deux appuis très rapprochés.
        self.note(self.before);
        let every = ouvertes::all();
        let mut v: Vec<HWND> = vec![];
        for h in self.recent.iter().filter_map(|h| ouvertes::listed(HWND(*h as *mut _))).chain(every.iter().copied()) {
            if every.contains(&h) && !v.contains(&h) {
                v.push(h);
            }
        }
        // Au-delà, elles ne tiendraient plus à l'écran.
        v.truncate(100);
        // Déjà dans l'une d'elles, on passe à la suivante. Depuis le bureau, on revient à la dernière.
        let inside = v.first().is_some_and(|h| ouvertes::listed(self.before) == Some(*h));
        self.views = v.iter().map(|h| View::new(self.under, *h)).collect();
        let known = ICONS.lock();
        let all: Vec<Opened> = v.iter().zip(&self.views).map(|(h, t)| Opened { id: h.0 as isize, name: ouvertes::name(*h), icon: known.get(&(h.0 as isize)).cloned(), size: t.as_ref().and_then(|t| t.size()).unwrap_or_else(|| ouvertes::size(*h)) }).collect();
        drop(known);
        let n = all.len();
        self.b.open(all);
        self.b.chosen = match (back, inside) {
            _ if n == 0 => 0,
            (true, _) => n - 1,
            (false, i) => (i as usize).min(n - 1),
        };
        self.fit();
    }
    /// Au milieu de l'écran où est la souris.
    fn fit(&mut self) {
        let (r, scale) = screen();
        self.scale = scale;
        self.b.fit(vec2((r.right - r.left) as f32 * 0.86, (r.bottom - r.top) as f32 * 0.80) / scale);
        let size = (self.b.layout.size + vec2(2.0 * AROUND, 2.0 * AROUND)) * scale;
        let (w, h) = (size.x.round() as i32, size.y.round() as i32);
        let (x, y) = ((r.left + r.right - w) / 2, (r.top + r.bottom - h) / 2);
        self.place = RECT { left: x, top: y, right: x + w, bottom: y + h };
    }
    /// Met les deux fenêtres à cette place, au-dessus de tout.
    fn stand(&self) {
        let r = self.place;
        for h in [self.under, self.glass] {
            let _ = unsafe { SetWindowPos(h, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_SHOWWINDOW | SWP_NOACTIVATE) };
        }
    }
    /// Met l'image et les aperçus à leur taille.
    fn settle(&mut self) {
        let r = self.place;
        if let Some(Err(e)) = self.canvas.as_mut().map(|c| c.resize(((r.right - r.left).max(8) as u32, (r.bottom - r.top).max(8) as u32))) {
            return self.lost(e);
        }
        for ((t, v), w) in self.views.iter().zip(&self.b.layout.views).zip(&self.b.windows) {
            if let Some(t) = t {
                // Un peu plus grand que le trou, sans se déformer : le bureau ne se voit jamais entre les deux.
                let (c, hole) = ((v.center() + vec2(AROUND, AROUND)) * self.scale, v.size() * self.scale + vec2(2.0, 2.0));
                let half = w.size * (hole.x / w.size.x).max(hole.y / w.size.y) / 2.0;
                t.place(RECT { left: (c.x - half.x).floor() as i32, top: (c.y - half.y).floor() as i32, right: (c.x + half.x).ceil() as i32, bottom: (c.y + half.y).ceil() as i32 }, self.shown);
            }
        }
    }
    fn soft(&self) -> i32 {
        ((5.0 * self.scale).round() as i32).clamp(4, 14)
    }

    /// A-t-il quitté l'écran depuis assez longtemps ?
    fn is_past(&self) -> bool {
        self.left.is_none_or(|l| l.elapsed() > Duration::from_millis(250))
    }
    /// Notre raccourci est-il arrivé ? Il donne le droit de passer devant, ou d'y mettre une autre fenêtre.
    fn is_allowed(&self) -> bool {
        unsafe { PeekMessageW(&mut MSG::default(), Some(self.glass), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool()
    }
    /// Passe devant, comme celui de Windows : un jeu relâche alors la souris, et le menu ouvert s'en va. Alt est tenu : surtout ne
    /// pas le presser à la place de la personne.
    fn lead(&self, game: bool) -> bool {
        unsafe { SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], std::mem::size_of::<INPUT>() as i32) };
        if menu::try_front(self.glass) {
            return true;
        }
        clavier::press(&[(clavier::NOTHING, false), (clavier::NOTHING, true)]);
        let t = Instant::now();
        while !self.is_allowed() && t.elapsed() < Duration::from_millis(25) {
            std::thread::sleep(Duration::from_millis(1));
        }
        // Un jeu reste chez lui : on ne se mêle jamais de son clavier.
        menu::try_front(self.glass) || !game && menu::front_quietly(self.glass)
    }
    /// Un premier Tab. Tout se prépare ; le panneau se montrera si Alt reste tenu.
    fn begin(&mut self, back: bool) {
        if self.phase != Phase::Hidden {
            // Il s'effaçait encore.
            self.hide();
        }
        self.events.clear();
        #[cfg(feature = "essai")]
        SEEN.lock().0.clear();
        self.list(back);
        if self.b.windows.is_empty() {
            // Rien d'ouvert : rien à montrer.
            return self.hide();
        }
        // À peine parti, il serait encore sur la photo : la précédente ira très bien.
        if self.is_past() {
            self.camera.shoot(self.place, self.soft());
        }
        self.phase = Phase::Waiting(Instant::now());
        self.next = Some(Instant::now() + DELAY);
    }
    fn open(&mut self, asked: Instant) {
        let game = veille::is_full() && !menu::is_shell(self.before);
        self.stand();
        self.still = Some(cursor());
        self.settle();
        if self.canvas.is_none() {
            return;
        }
        if !self.lead(game) {
            // Quelque chose garde la main : celui de Windows, lui, passera devant.
            self.hide();
            return alttab::theirs();
        }
        if self.b.back.is_none() || self.is_past() {
            let r = self.place;
            let back = self.camera.take(r).unwrap_or_else(|| behind(r, self.soft()));
            self.b.back = Some(self.ctx.load_texture("derrière", back, TextureOptions::LINEAR));
        }
        self.phase = Phase::Opening(Instant::now() - Duration::from_millis(12));
        self.wait(20);
        self.draw();
        // Une icône a pu changer depuis la dernière fois.
        let _ = self.icons.send(self.b.windows.iter().map(|w| w.id).collect());
        #[cfg(feature = "essai")]
        {
            println!("        Alt + Tab ouvert en {:.1?} depuis Tab, {} fenêtres", asked.elapsed(), self.b.windows.len());
            SEEN.lock().1.push(asked.elapsed().as_secs_f32() * 1000.0);
        }
        let _ = asked;
    }
    /// S'en va en douceur.
    fn close(&mut self) {
        alttab::ON.store(false, Relaxed);
        if self.is_seen() {
            self.phase = Phase::Closing(Instant::now());
            self.next = Some(Instant::now());
        } else if let Phase::Waiting(_) = self.phase {
            // Rien n'a été montré : rien à effacer.
            (self.phase, self.next) = (Phase::Hidden, None);
            self.views.clear();
        }
    }
    /// Alt est relâché, ou une fenêtre a été cliquée : on y va.
    fn go(&mut self, released: bool) {
        let Some(w) = self.b.windows.get(self.b.chosen).map(|w| HWND(w.id as *mut _)).filter(|_| self.is_seen() || matches!(self.phase, Phase::Waiting(_))) else {
            return self.close();
        };
        // Le relâchement d'Alt est pour ce qui est encore devant, jamais pour la fenêtre qui arrive. Notre raccourci l'accompagne.
        let (t, mut allowed) = (Instant::now(), false);
        while released && t.elapsed() < Duration::from_millis(25) {
            allowed |= self.is_allowed();
            if allowed && unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } >= 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        if unsafe { !IsWindow(Some(w)).as_bool() } {
            return self.quit();
        }
        if !allowed {
            unsafe { SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], std::mem::size_of::<INPUT>() as i32) };
        }
        ouvertes::go(w);
        if unsafe { GetForegroundWindow() } == self.glass {
            // Windows a hésité : une deuxième demande, plus directe.
            let _ = unsafe { SetForegroundWindow(w) };
        } else if !self.is_seen() && ouvertes::listed(self.before) != Some(w) {
            // Un appui bref, et la fenêtre d'avant est toujours là : seul celui de Windows y arrivera.
            let t = Instant::now();
            while unsafe { GetForegroundWindow() } == self.before {
                if t.elapsed() > Duration::from_millis(60) {
                    alttab::theirs();
                    break;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        self.close();
    }
    /// Échap : la fenêtre d'avant reprend sa place.
    fn quit(&mut self) {
        if self.is_seen() && !self.small && unsafe { IsIconic(self.before) }.as_bool() {
            // Un vieux jeu en plein écran s'est réduit tout seul en nous laissant la main : il la retrouve.
            ouvertes::go(self.before);
        } else if self.is_seen() && unsafe { GetForegroundWindow() } == self.glass {
            let there = |h: &HWND| unsafe { IsWindowVisible(*h).as_bool() && !IsIconic(*h).as_bool() };
            // Le menu Démarrer s'est refermé entre-temps : la dernière fenêtre utilisée, alors.
            if let Some(h) = Some(self.before).into_iter().chain(self.b.windows.iter().map(|w| HWND(w.id as *mut _))).find(there) {
                let _ = unsafe { SetForegroundWindow(h) };
            }
        }
        self.close();
    }

    fn hear(&mut self, w: Word) -> bool {
        match w {
            Word::Stop => return false,
            Word::Asked(back, n) => {
                if alttab::LINE.take(n) {
                    self.begin(back);
                }
            }
            Word::Step(s) => {
                if self.is_seen() || matches!(self.phase, Phase::Waiting(_)) {
                    self.b.step(s);
                    // Un deuxième pas : la personne cherche, autant tout montrer tout de suite.
                    self.next = Some(Instant::now());
                }
            }
            Word::Go => self.go(true),
            Word::Quit => self.quit(),
            Word::News => {
                let known = ICONS.lock();
                self.b.windows.iter_mut().for_each(|w| w.icon = known.get(&w.id).cloned().or(w.icon.take()));
                drop(known);
                if self.is_seen() {
                    self.next = Some(Instant::now());
                }
            }
            Word::Front(h) => {
                let h = HWND(h as *mut _);
                self.note(h);
                if let Some(w) = ouvertes::listed(h).filter(|w| !ICONS.lock().contains_key(&(w.0 as isize))) {
                    let _ = self.icons.send(vec![w.0 as isize]);
                }
            }
            // Un clic à côté le referme. Sinon, c'est une fenêtre qui s'est mise devant toute seule : le clavier est lu ailleurs.
            Word::Away => {
                let pressed = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|b| unsafe { GetAsyncKeyState(b.0 as i32) } < 0);
                if self.is_seen() && pressed {
                    self.close();
                }
            }
            // Un vieux jeu qui perd la main rend à l'écran sa taille d'avant : le panneau reste, à sa nouvelle place.
            Word::Resized => {
                if self.is_seen() {
                    self.fit();
                    self.settle();
                    self.stand();
                    self.next = Some(Instant::now());
                }
            }
            _ if !self.is_seen() => {}
            Word::Move(x, y) => {
                let p = cursor();
                if self.still.is_some_and(|s| (s.x - p.x).abs().max((s.y - p.y).abs()) <= 3) {
                    return true;
                }
                self.still = None;
                self.tell(Event::PointerMoved(egui::pos2(x as f32, y as f32) / self.scale));
            }
            Word::Button(down, x, y) => {
                self.still = None;
                let q = egui::pos2(x as f32, y as f32) / self.scale;
                if down && !Rect::from_min_size(egui::pos2(AROUND, AROUND), self.b.layout.size).contains(q) {
                    // Dans son ombre : c'est à côté.
                    self.quit();
                } else {
                    self.tell(Event::PointerMoved(q));
                    self.tell(Event::PointerButton { pos: q, button: PointerButton::Primary, pressed: down, modifiers: Modifiers::NONE });
                }
            }
            Word::Gone => self.tell(Event::PointerGone),
        }
        true
    }
    fn tell(&mut self, e: Event) {
        self.events.push(e);
        self.next = Some(Instant::now());
    }

    /// Quand dessiner la prochaine image. `None` : quand quelque chose arrivera.
    fn due(&self) -> Option<Duration> {
        self.next.map(|n| n.saturating_duration_since(Instant::now()))
    }

    fn draw(&mut self) {
        self.next = None;
        if self.canvas.is_none() {
            return self.build();
        }
        let part = |t: Instant, all: Duration| (t.elapsed().as_secs_f32() / all.as_secs_f32()).min(1.0);
        match self.phase {
            Phase::Hidden => {}
            Phase::Waiting(t) => self.open(t),
            Phase::Opening(t) => {
                let k = part(t, OPENING);
                self.draw_at(k);
                if self.phase == Phase::Opening(t) {
                    if k >= 1.0 {
                        self.phase = Phase::Open;
                    }
                    self.next = Some(Instant::now());
                }
            }
            Phase::Open => {
                self.draw_at(1.0);
                // Alt relâché sans qu'on l'ait vu, session verrouillée par exemple : on ne reste pas ouvert pour rien.
                if self.phase == Phase::Open {
                    if unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } >= 0 && alttab::ON.load(Relaxed) {
                        self.quit();
                    } else {
                        let soon = Instant::now() + Duration::from_millis(200);
                        self.next = Some(self.next.map_or(soon, |n| n.min(soon)));
                    }
                }
            }
            Phase::Closing(t) => {
                let k = part(t, CLOSING);
                if k < 1.0 {
                    self.draw_at(1.0 - k);
                    self.next = Some(Instant::now());
                } else {
                    self.hide();
                }
            }
        }
    }
    fn draw_at(&mut self, shown: f32) {
        if self.fonts != polices::version() {
            self.fonts = polices::version();
            self.ctx.set_fonts(polices::all());
        }
        let (r, s) = (self.place, self.scale);
        let size = vec2((r.right - r.left) as f32, (r.bottom - r.top) as f32) / s;
        let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), max_texture_side: Some(8192), time: Some(self.birth.elapsed().as_secs_f64()), focused: true, events: std::mem::take(&mut self.events), ..Default::default() };
        raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(s);
        let mut clicked = None;
        let mut out = {
            let (b, views) = (&mut self.b, &self.views);
            self.ctx.run_ui(raw, |ui| {
                clicked = b.show(ui, shown, |p, i, r, round| {
                    // Le verre est percé en entier, même à moitié montré : c'est l'aperçu qui apparaît, dessous.
                    if views.get(i).is_some_and(|v| v.is_some()) {
                        let mut p = p.clone();
                        p.set_opacity(1.0);
                        p.add(RectShape::filled(r, round, Color32::WHITE).with_texture(HOLE, Rect::ZERO));
                    }
                })
            })
        };
        let wait = out.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        let shapes = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        if self.shown != shown {
            self.views.iter().flatten().for_each(|v| v.fade(shown));
            self.shown = shown;
        }
        let done = self.canvas.as_mut().map(|c| c.paint(&shapes, &out.textures_delta, out.pixels_per_point));
        out.textures_delta.clear();
        if let Some(Err(e)) = done {
            return self.lost(e);
        }
        if self.is_seen() && wait < Duration::from_secs(60) {
            self.next = Some(Instant::now() + wait);
        }
        #[cfg(feature = "essai")]
        {
            let names: Vec<&str> = self.b.windows.iter().map(|w| w.name.as_str()).collect();
            let mut seen = SEEN.lock();
            seen.0 = format!("montré={:.0} choix={} parmi {}", shown * 100.0, self.b.windows.get(self.b.chosen).map_or("rien", |w| w.name.as_str()), names.join(" | "));
            seen.2 = self.b.layout.tiles.iter().map(|t| (self.place.left + ((t.center().x + AROUND) * s) as i32, self.place.top + ((t.center().y + AROUND) * s) as i32)).collect();
        }
        if let Some(i) = clicked.filter(|_| self.is_seen()) {
            self.b.chosen = i;
            self.go(false);
        }
    }
}

/// L'Alt + Tab en verre, tant qu'on le garde. Lâché, celui de Windows revient.
pub struct Switcher {
    over: Arc<AtomicBool>,
    gone: Receiver<()>,
}
impl Switcher {
    pub fn start() -> Switcher {
        let (left, gone) = channel();
        let over = Arc::new(AtomicBool::new(false));
        let o = over.clone();
        std::thread::spawn(move || {
            // S'il tombe, Windows reprend la main aussitôt, et il se relève : trois fois, pas plus.
            for _ in 0..3 {
                if std::panic::catch_unwind(AssertUnwindSafe(run)).is_ok() || o.load(Relaxed) {
                    break;
                }
                crate::journal!("Alt + Tab est tombé");
                std::thread::sleep(Duration::from_secs(2));
            }
            let _ = left.send(());
        });
        Switcher { over, gone }
    }
}
impl Drop for Switcher {
    fn drop(&mut self) {
        self.over.store(true, Relaxed);
        post(STOP);
        let _ = self.gone.recv_timeout(Duration::from_secs(2));
    }
}

/// Va chercher les icônes, sans jamais faire attendre le panneau.
fn keep_icons(asked: Receiver<Vec<isize>>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
    }
    while let Ok(all) = asked.recv() {
        let had = polices::version();
        all.iter().for_each(|id| polices::prepare(&ouvertes::name(HWND(*id as *mut _))));
        if polices::version() != had {
            post(NEWS);
        }
        for id in all {
            // La même que la dernière fois, presque toujours.
            if let Some(i) = ouvertes::icon(HWND(id as *mut _)).filter(|i| !ICONS.lock().get(&id).is_some_and(|k| **k == *i)) {
                ICONS.lock().insert(id, Arc::new(i));
                post(NEWS);
            }
        }
        ICONS.lock().retain(|id, _| unsafe { IsWindow(Some(HWND(*id as *mut _))) }.as_bool());
    }
}

fn run() {
    // Ce fil travaille très peu, mais quand on l'appelle, il passe avant les autres.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let windows = match unsafe { Windows::open() } {
        Ok(w) => w,
        Err(e) => return crate::journal!("Alt + Tab : {e:#}"),
    };
    let (icons, asked) = channel();
    std::thread::spawn(move || keep_icons(asked));
    let _ = icons.send(ouvertes::all().iter().map(|h| h.0 as isize).collect());
    let mut p = Panel::new(&windows, icons);
    let deaf = clavier::Deaf(&alttab::LINE);
    WINDOW.store(windows.glass.0 as isize, Relaxed);
    crate::journal!("Alt + Tab prêt");
    'life: loop {
        #[cfg(feature = "essai")]
        if FALL.swap(false, Relaxed) {
            panic!("tombé exprès, pour l'essai");
        }
        // Si ce fil se fige quelque part, cela se verra : Alt + Tab retourne alors à Windows.
        alttab::LINE.work(true);
        let mut m = MSG::default();
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        for w in INBOX.with(|i| std::mem::take(&mut *i.borrow_mut())) {
            if !p.hear(w) {
                break 'life;
            }
        }
        if INBOX.with(|i| !i.borrow().is_empty()) {
            continue;
        }
        // Dessiner, dès que l'écran a pris l'image d'avant. En attendant, les gestes sont écoutés.
        let now = p.due().is_some_and(|d| d.is_zero());
        if now && (std::mem::take(&mut p.slot) || p.wait(0)) {
            p.draw();
            continue;
        }
        let (signal, ms) = match p.due() {
            None => (None, INFINITE),
            Some(_) if now => (p.canvas.as_ref().map(|c| c.signal()), 250),
            Some(d) => (None, d.as_millis().clamp(1, 60_000) as u32),
        };
        alttab::LINE.work(false);
        let r = unsafe { MsgWaitForMultipleObjectsEx(signal.as_ref().map(std::slice::from_ref), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        // Le signal est venu, ou il tarde trop : on dessine quand même.
        p.slot = now && (r == WAIT_TIMEOUT || signal.is_some() && r == WAIT_OBJECT_0);
    }
    drop(deaf);
    drop(p);
    drop(windows);
}

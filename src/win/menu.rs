//! Le menu Démarrer en verre, côté Windows : sa fenêtre, toujours prête, ce qui la remplit, et ce qu'il fait.
//! Une seule règle : tout ce que Windows dit à la fenêtre est noté, puis lu l'un après l'autre par le même fil.
use super::derriere::{behind, Camera};
use super::peintre::Canvas;
use super::{applis, arret, clavier, dessus, economiseur, partout, reseau, touche, veille, zone};
use crate::app::Shared;
use crate::config::Config;
use crate::polices;
use crate::menu::temps::Now;
use crate::menu::partout::{is_program, shown};
use crate::menu::{is_path, meteo, reglages, Act, App, Menu, Stage, Stock, Towns, AROUND, GAP, SIZE};
use anyhow::Result;
use eframe::egui::{self, pos2, vec2, Event, Key, Modifiers, MouseWheelSource, MouseWheelUnit, PointerButton, Pos2, Rect, TextureOptions, TouchPhase, ViewportId};
use parking_lot::Mutex;
use std::cell::{Cell, RefCell};
use std::panic::AssertUnwindSafe;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::*;
use windows::Win32::System::SystemInformation::GetLocalTime;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThread, GetCurrentThreadId, SetThreadPriority, INFINITE, THREAD_PRIORITY_HIGHEST};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{SHAppBarMessage, ABM_GETSTATE, ABS_AUTOHIDE, APPBARDATA};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("GlassDeskMenu");
/// La touche Windows vient d'être pressée seule (0), ou le bouton Démarrer : clic gauche (1) ou droit (2).
pub const ASK: u32 = WM_APP + 1;
/// La touche Windows vient d'être enfoncée : le menu s'ouvrira peut-être quand elle se relèvera.
pub const SOON: u32 = WM_APP + 5;
/// Quelque chose de nouveau à montrer.
const NEWS: u32 = WM_APP + 2;
const STOP: u32 = WM_APP + 3;
/// L'application demandée a été lancée.
const LAUNCHED: u32 = WM_APP + 4;
/// Essais : ce fil se fige, comme après une grosse panne.
#[cfg(feature = "essai")]
pub const FREEZE: u32 = WM_APP + 20;

/// Essais : ce fil tombe, comme sur une erreur imprévue.
#[cfg(feature = "essai")]
pub static FALL: AtomicBool = AtomicBool::new(false);

const OPENING: Duration = Duration::from_millis(150);
const CLOSING: Duration = Duration::from_millis(90);

/// Ce que le menu montre. Chacun y pose ce qu'il sait : applications, musique, météo.
struct Board {
    stock: Mutex<Stock>,
    window: AtomicIsize,
}
static BOARD: LazyLock<Board> = LazyLock::new(|| Board { stock: Mutex::default(), window: AtomicIsize::new(0) });

/// Essais : où il en est, le temps de chaque ouverture en millisecondes, et pour chaque image, quand et en combien de temps.
#[cfg(feature = "essai")]
pub static SEEN: Mutex<(String, Vec<f32>, Vec<(Instant, f32)>)> = Mutex::new((String::new(), vec![], vec![]));
#[cfg(feature = "essai")]
pub fn stock() -> Stock {
    BOARD.stock.lock().clone()
}

/// Une application de Windows porte-t-elle ce nom, tapé sans accent ?
pub fn knows(typed: &str) -> bool {
    // Par son nom ou par celui de son programme, qui compte pour six de plus. À une lettre près, ce n'est peut-être pas la bonne.
    BOARD.stock.lock().apps.iter().any(|a| crate::menu::recherche::rank_both(&a.plain, &a.program, typed).is_some_and(|r| r <= 3 || (6..=9).contains(&r)))
}
/// Change ce que le menu montre.
pub fn change(f: impl FnOnce(&mut Stock)) {
    f(&mut BOARD.stock.lock());
    post(NEWS, 0);
}
fn post(msg: u32, w: usize) {
    let h = BOARD.window.load(Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(h as *mut _)), msg, WPARAM(w), LPARAM(0));
        }
    }
}

// ---------------- Ce que Windows dit à la fenêtre ----------------

enum Word {
    /// S'ouvrir ou se fermer. Quel geste l'a demandé, et le numéro de la demande.
    Asked(usize, u32),
    Soon,
    News,
    Stop,
    Launched,
    /// Une autre fenêtre est passée devant.
    Away,
    /// Alt + F4 : à refermer.
    Shut,
    /// Un écran a changé de taille, ou s'est branché.
    Resized,
    /// La souris, en pixels.
    Move(i32, i32),
    Button(PointerButton, bool, i32, i32),
    Wheel(f32),
    Gone,
    Letter(char),
    Press(Key, bool, bool),
}
thread_local! {
    static INBOX: RefCell<Vec<Word>> = const { RefCell::new(vec![]) };
    static FOLLOWED: Cell<bool> = const { Cell::new(false) };
    /// La première moitié d'un signe qui en prend deux.
    static HALF: Cell<u16> = const { Cell::new(0) };
}
fn put(w: Word) {
    INBOX.with(|i| i.borrow_mut().push(w));
}

fn key(vk: usize) -> Option<Key> {
    Some(match VIRTUAL_KEY(vk as u16) {
        VK_ESCAPE => Key::Escape,
        VK_RETURN => Key::Enter,
        VK_BACK => Key::Backspace,
        VK_TAB => Key::Tab,
        VK_LEFT => Key::ArrowLeft,
        VK_RIGHT => Key::ArrowRight,
        VK_UP => Key::ArrowUp,
        VK_DOWN => Key::ArrowDown,
        _ => return None,
    })
}

unsafe extern "system" fn on_message(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let at = (lp.0 as i16 as i32, (lp.0 >> 16) as i16 as i32);
    let button = |b, down| {
        // La souris reste à nous tant qu'un bouton est tenu, même en sortant du panneau.
        if down {
            SetCapture(h);
        } else {
            let _ = ReleaseCapture();
        }
        put(Word::Button(b, down, at.0, at.1));
        LRESULT(0)
    };
    match m {
        ASK => put(Word::Asked(wp.0, lp.0 as u32)),
        SOON => put(Word::Soon),
        NEWS => put(Word::News),
        STOP => put(Word::Stop),
        LAUNCHED => put(Word::Launched),
        #[cfg(feature = "essai")]
        FREEZE => std::thread::sleep(Duration::from_millis(wp.0 as u64)),
        WM_ACTIVATE if wp.0 as u32 & 0xffff == WA_INACTIVE => put(Word::Away),
        WM_CLOSE => put(Word::Shut),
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
        WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => return button(PointerButton::Primary, true),
        WM_LBUTTONUP => return button(PointerButton::Primary, false),
        WM_RBUTTONDOWN | WM_RBUTTONDBLCLK => return button(PointerButton::Secondary, true),
        WM_RBUTTONUP => return button(PointerButton::Secondary, false),
        WM_MOUSEWHEEL => put(Word::Wheel((wp.0 >> 16) as i16 as f32 / 120.0)),
        WM_KEYDOWN | WM_KEYUP => {
            if let Some(k) = key(wp.0) {
                put(Word::Press(k, m == WM_KEYDOWN, lp.0 & (1 << 30) != 0));
            }
        }
        WM_CHAR => {
            let c = wp.0 as u16;
            if (0xD800..0xDC00).contains(&c) {
                HALF.set(c);
            } else {
                let all = [HALF.replace(0), c];
                let from = if all[0] == 0 { &all[1..] } else { &all[..] };
                char::decode_utf16(from.iter().copied()).flatten().filter(|c| !c.is_control()).for_each(|c| put(Word::Letter(c)));
            }
        }
        _ => return DefWindowProcW(h, m, wp, lp),
    }
    LRESULT(0)
}

/// La fenêtre, tant qu'on la garde. Lâchée, même après une erreur, son raccourci est libre et plus rien ne peut lui parler.
struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        BOARD.window.store(0, Relaxed);
        touche::LINE.ready.store(false, Relaxed);
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

unsafe fn open_window() -> Result<HWND> {
    let me = GetModuleHandleW(None)?;
    let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.into(), lpszClassName: CLASS, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
    RegisterClassW(&class);
    Ok(CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOREDIRECTIONBITMAP, CLASS, w!("Menu Démarrer de GlassDesk"), WS_POPUP, 0, 0, 8, 8, None, None, Some(me.into()), None)?)
}

// ---------------- Où il s'ouvre ----------------

/// La fenêtre du menu, en pixels, et où est le panneau dedans.
#[derive(Clone, Copy, PartialEq)]
struct Spot {
    place: RECT,
    stage: Stage,
    scale: f32,
}

fn number(path: PCWSTR, name: PCWSTR) -> Option<u32> {
    let (mut v, mut n) = (0u32, 4u32);
    unsafe { RegGetValueW(HKEY_CURRENT_USER, path, name, RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n)) }.is_ok().then_some(v)
}

/// Sur l'écran de la souris, contre la barre des tâches.
fn spot() -> Spot {
    unsafe {
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let m = MonitorFromPoint(p, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(m, &mut i);
        let (mut dx, mut dy) = (96, 96);
        let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
        // Rien n'est réservé à la barre : elle se cache peut-être. Seul l'explorateur le sait.
        let mut bar = APPBARDATA { cbSize: std::mem::size_of::<APPBARDATA>() as u32, ..Default::default() };
        let hides = i.rcWork == i.rcMonitor && SHAppBarMessage(ABM_GETSTATE, &mut bar) as u32 & ABS_AUTOHIDE != 0;
        let left = number(w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Advanced"), w!("TaskbarAl")) == Some(0);
        place(i.rcMonitor, i.rcWork, dx as f32 / 96.0, hides, left)
    }
}
/// `work` : l'écran sans la barre. `hides` : la barre se cache, et ne réserve pas sa place. `left` : les icônes sont à gauche.
fn place(all: RECT, mut work: RECT, dpi: f32, hides: bool, left: bool) -> Spot {
    if hides && work == all {
        work.bottom -= (48.0 * dpi) as i32;
    }
    let (w, h) = ((work.right - work.left) as f32, (work.bottom - work.top) as f32);
    // Un petit écran très agrandi : le menu rapetisse pour tenir en entier.
    let scale = dpi.min(h / (SIZE.y + GAP + 8.0)).min(w / (SIZE.x + 2.0 * GAP));
    let px = |v: f32| (v * scale).round() as i32;
    let (wide, high, gap) = (px(SIZE.x), px(SIZE.y), px(GAP));
    let (mx, my) = (if left { work.left + gap } else { (work.left + work.right - wide) / 2 }, work.top + (work.bottom - work.top - high) / 2);
    // Du côté de la barre, en bas presque toujours.
    let (x, y, from) = if work.top > all.top {
        (mx, work.top + gap, vec2(0.0, -GAP))
    } else if work.left > all.left {
        (work.left + gap, my, vec2(-GAP, 0.0))
    } else if work.right < all.right {
        (work.right - gap - wide, my, vec2(GAP, 0.0))
    } else {
        (mx, work.bottom - gap - high, vec2(0.0, GAP))
    };
    // Son ombre s'arrête à la barre, qui garde ainsi tous ses clics.
    let a = px(AROUND);
    let r = RECT { left: (x - a).max(work.left), top: (y - a).max(work.top), right: (x + wide + a).min(work.right), bottom: (y + high + a).min(work.bottom) };
    Spot { place: r, stage: Stage { left: (x - r.left) as f32 / scale, top: (y - r.top) as f32 / scale, from }, scale }
}

/// L'étendue du flou, derrière lui : la même à l'œil, quelle que soit la finesse de l'écran.
fn soft(r: RECT) -> i32 {
    ((5.0 * (r.bottom - r.top) as f32 / 626.0).round() as i32).clamp(4, 14)
}

pub(super) fn moment() -> Now {
    let t = unsafe { GetLocalTime() };
    Now { year: t.wYear as i32, month: t.wMonth as u32, day: t.wDay as u32, weekday: t.wDayOfWeek as u32, hour: t.wHour as u32, minute: t.wMinute as u32, unix: unix() }
}
fn unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or_default()
}

pub(super) fn try_front(h: HWND) -> bool {
    unsafe {
        let _ = SetForegroundWindow(h);
        let _ = SetFocus(Some(h));
        GetForegroundWindow() == h
    }
}
/// Passe devant toutes les autres fenêtres, et reçoit les touches. Windows s'en méfie : chaque essai insiste un peu plus.
/// `key` : la touche Windows vient d'être pressée. `game` : un jeu est devant. Renvoie l'essai qui a marché, ou zéro.
pub(super) fn front(h: HWND, key: bool, game: bool) -> usize {
    // Un mouvement de souris nul suffit presque toujours.
    unsafe { SendInput(&[INPUT { r#type: INPUT_MOUSE, ..Default::default() }], std::mem::size_of::<INPUT>() as i32) };
    if try_front(h) {
        return 1;
    }
    if key {
        // Le raccourci réservé au menu arrive un instant après elle.
        let (t, mut m) = (Instant::now(), MSG::default());
        while t.elapsed() < Duration::from_millis(25) && !unsafe { PeekMessageW(&mut m, Some(h), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }.as_bool() {
            std::thread::sleep(Duration::from_millis(1));
        }
        #[cfg(feature = "essai")]
        {
            let mut b = [0u16; 64];
            let n = unsafe { GetClassNameW(GetForegroundWindow(), &mut b) }.max(0) as usize;
            clavier::trace(format!("devant refusé : « {} » garde la main, raccourci {} en {:.0?}", String::from_utf16_lossy(&b[..n]), if m.message == WM_HOTKEY { "reçu" } else { "jamais reçu" }, t.elapsed()));
        }
        if try_front(h) {
            return 2;
        }
    }
    touche::unlock();
    if try_front(h) {
        return 3;
    }
    // Un jeu reste chez lui : on ne se mêle jamais de son clavier.
    if game {
        return 0;
    }
    if front_quietly(h) { 4 } else { 0 }
}
/// Passe devant sans rien presser, comme si les deux fenêtres n'avaient qu'un seul clavier.
pub(super) fn front_quietly(h: HWND) -> bool {
    unsafe {
        if try_front(h) {
            return true;
        }
        let there = GetForegroundWindow();
        let (mine, other) = (GetCurrentThreadId(), GetWindowThreadProcessId(there, None));
        if other == 0 || other == mine || IsHungAppWindow(there).as_bool() || !AttachThreadInput(mine, other, true).as_bool() {
            return false;
        }
        let ok = try_front(h);
        let _ = AttachThreadInput(mine, other, false);
        ok
    }
}
/// Les fenêtres de Windows lui-même : on ne leur rend pas la main, on la laisse à la suivante.
pub(super) fn is_shell(h: HWND) -> bool {
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    matches!(String::from_utf16_lossy(&b[..n]).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "Progman" | "WorkerW" | "Windows.UI.Core.CoreWindow" | "XamlExplorerHostIslandWindow" | "")
}

// ---------------- Le menu ----------------

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Hidden,
    Opening(Instant),
    Open,
    /// `true` : une application s'ouvre, elle prendra la main.
    Closing(Instant, bool),
    /// Fermé pour les yeux, mais encore devant : l'application qui s'ouvre passera ainsi devant à son tour.
    Leaving(Instant),
}

struct Face {
    h: HWND,
    shared: Arc<Shared>,
    ctx: egui::Context,
    menu: Menu,
    canvas: Option<Canvas>,
    broken: bool,
    phase: Phase,
    spot: Option<Spot>,
    events: Vec<Event>,
    next: Option<Instant>,
    /// La place est libre pour une nouvelle image.
    slot: bool,
    birth: Instant,
    /// La fenêtre qui était devant, et si c'était un jeu.
    before: isize,
    game: bool,
    opened: Instant,
    closed: Option<Instant>,
    /// Quand la fenêtre a quitté l'écran.
    left: Option<Instant>,
    camera: Camera,
    /// Un clic à refaire sur ce qu'il y a dessous, et depuis quand.
    passing: Option<(PointerButton, Instant)>,
    /// Les images des applications sont-elles déjà sur la carte graphique ?
    warm: Option<Instant>,
    /// Les polices en place : d'autres ont pu s'ajouter, pour un titre de musique.
    fonts: u32,
    work: Sender<Work>,
    sky: Sender<Sky>,
    disks: partout::Seeker,
    #[cfg(feature = "essai")]
    asked: Option<Instant>,
    _guard: clavier::Guard,
}

impl Face {
    fn new(h: HWND, shared: Arc<Shared>, work: Sender<Work>, sky: Sender<Sky>, disks: partout::Seeker) -> Face {
        let mut f = Face {
            h,
            shared,
            ctx: egui::Context::default(),
            menu: Menu::default(),
            canvas: None,
            broken: false,
            phase: Phase::Hidden,
            spot: None,
            events: vec![],
            next: None,
            slot: false,
            birth: Instant::now(),
            before: 0,
            game: false,
            opened: Instant::now(),
            closed: None,
            left: None,
            camera: Camera::new(),
            passing: None,
            warm: None,
            fonts: 0,
            work,
            sky,
            disks,
            #[cfg(feature = "essai")]
            asked: None,
            _guard: clavier::Guard::start(h, touche::EAR),
        };
        f.build();
        f
    }

    /// Prépare la carte graphique. À refaire quand elle a été perdue, après une mise à jour de son pilote par exemple.
    fn build(&mut self) {
        self.ctx = egui::Context::default();
        self.fonts = polices::version();
        crate::ui::style(&self.ctx);
        self.menu = Menu::default();
        let new = Canvas::new(self.h, (640, 566));
        // Une seule ligne dans le journal, même si cela dure.
        if let (Err(e), false) = (&new, self.broken) {
            crate::journal!("menu Démarrer : {e:#}");
        }
        self.broken = new.is_err();
        self.canvas = new.ok();
        touche::LINE.ready.store(self.canvas.is_some(), Relaxed);
        if self.canvas.is_none() {
            // Un pilote en pleine mise à jour revient au bout de quelques secondes. En attendant, Windows garde son menu.
            self.next = Some(Instant::now() + Duration::from_secs(5));
        }
        self.warm_up();
    }
    /// Dessine une fois sans rien montrer : la première ouverture sera aussi rapide que les autres.
    fn warm_up(&mut self) {
        if self.phase != Phase::Hidden || self.canvas.is_none() {
            return;
        }
        let s = spot();
        self.settle(s);
        self.menu.reset();
        self.wait(60);
        self.draw_at(1.0);
        self.blank();
    }
    fn wait(&self, ms: u32) -> bool {
        self.canvas.as_ref().is_none_or(|c| c.wait(ms))
    }
    fn settle(&mut self, s: Spot) {
        self.menu.stage = s.stage;
        self.spot = Some(s);
        let size = ((s.place.right - s.place.left).max(8) as u32, (s.place.bottom - s.place.top).max(8) as u32);
        if let Some(Err(e)) = self.canvas.as_mut().map(|c| c.resize(size)) {
            self.lost(e);
        }
    }
    fn lost(&mut self, e: anyhow::Error) {
        crate::journal!("menu Démarrer, la carte graphique a été perdue : {e:#}");
        self.canvas = None;
        touche::LINE.ready.store(false, Relaxed);
        unsafe {
            let _ = ShowWindow(self.h, SW_HIDE);
        }
        self.phase = Phase::Hidden;
        self.next = None;
        self.build();
    }

    /// Se met à cette place.
    fn stand(&mut self, s: Spot) {
        self.settle(s);
        if self.canvas.is_some() {
            let r = s.place;
            let _ = unsafe { SetWindowPos(self.h, Some(HWND_TOPMOST), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE) };
        }
    }
    /// Un vieux jeu en plein écran se réduit tout seul quand il perd la main, et Windows met alors une autre fenêtre devant. Personne
    /// n'a rien demandé : aucun clic, et ce n'est pas notre Alt + Tab.
    fn is_dropped(&self) -> bool {
        let there = unsafe { GetForegroundWindow() };
        let pressed = [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON].iter().any(|b| unsafe { GetAsyncKeyState(b.0 as i32) } < 0);
        self.is_seen() && self.game && self.opened.elapsed() < Duration::from_secs(3) && unsafe { IsIconic(HWND(self.before as *mut _)) }.as_bool() && !pressed && !super::bascule::is_mine(there)
    }
    /// Passe devant. `None` : un jeu garde la main, et Windows ouvre son menu à la place.
    fn lead(&mut self, key: bool, game: bool) -> Option<usize> {
        let n = front(self.h, key, game);
        if n == 0 && game {
            self.hide();
            touche::theirs(false);
            return None;
        }
        Some(n)
    }

    fn is_seen(&self) -> bool {
        matches!(self.phase, Phase::Opening(_) | Phase::Open)
    }

    /// `key` : avec la touche Windows, pas avec le bouton.
    fn open(&mut self, key: bool) {
        let before = unsafe { GetForegroundWindow() };
        // La recherche de Windows couvre parfois l'écran, elle aussi : ce n'est pas un jeu.
        let game = veille::is_full() && !is_shell(before);
        self.game = game;
        if let Phase::Closing(..) = self.phase {
            // À peine fermé, le voilà rappelé : ce qu'il y a derrière n'a pas changé.
            self.menu.reset();
            self.phase = Phase::Opening(Instant::now());
            (self.opened, self.next) = (Instant::now(), Some(Instant::now()));
            if self.lead(false, game).is_some() && game {
                dessus::show(before);
            }
            return;
        }
        let t = Instant::now();
        // Avant tout le reste, la fenêtre se montre, encore vide, et prend les touches : une lettre tapée aussitôt n'ira pas ailleurs.
        unsafe {
            let _ = SetWindowPos(self.h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE);
        }
        let Some(ahead) = self.lead(key, game) else { return };
        let keys = t.elapsed();
        self.before = if is_shell(before) || before == self.h { 0 } else { before.0 as isize };
        let s = spot();
        let same = self.spot == Some(s);
        self.stand(s);
        if self.canvas.is_none() {
            return;
        }
        // Comme avec le menu de Windows, la barre des tâches revient par-dessus le jeu.
        if game {
            dessus::show(before);
        }
        self.menu.reset();
        // Fermé à l'instant, et encore à l'écran peut-être : il se photographierait lui-même. Ce qu'il y a derrière n'a pas changé.
        if !(same && self.menu.back.is_some() && self.left.is_some_and(|l| t - l < Duration::from_millis(250))) {
            let back = self.camera.take(s.place).unwrap_or_else(|| behind(s.place, soft(s.place)));
            self.menu.back = Some(self.ctx.load_texture("derrière", back, TextureOptions::LINEAR));
        }
        let glass = t.elapsed() - keys;
        self.events.clear();
        self.opened = Instant::now();
        self.phase = Phase::Opening(Instant::now() - Duration::from_millis(12));
        self.wait(20);
        self.draw();
        #[cfg(feature = "essai")]
        {
            println!("        ouvert en {:.1?} : touches {keys:.1?} (devant à l'essai {ahead}), verre {glass:.1?}, attente avant {:.1?}", t.elapsed(), self.asked.take().map(|a| t - a).unwrap_or_default());
            SEEN.lock().1.push(t.elapsed().as_secs_f32() * 1000.0);
        }
        let _ = (ahead, keys, glass);
        let _ = self.work.send(Work::Look);
        let _ = self.sky.send(Sky::Now);
        self.disks.opened();
        super::musique::wake();
    }

    /// Se ferme en douceur. `back` : la fenêtre d'avant retrouve les touches.
    fn close(&mut self, back: bool, launch: bool) {
        if !self.is_seen() {
            return;
        }
        self.phase = Phase::Closing(Instant::now(), launch);
        self.disks.closed();
        (self.closed, self.next) = (Some(Instant::now()), Some(Instant::now()));
        let b = HWND(self.before as *mut _);
        if back && self.before != 0 && unsafe { IsWindow(Some(b)).as_bool() && !IsIconic(b).as_bool() } {
            let _ = unsafe { SetForegroundWindow(b) };
        }
    }
    /// Une image vide, prête pour la prochaine ouverture.
    fn blank(&mut self) {
        self.wait(60);
        let r = self.canvas.as_mut().map(|c| c.paint(&[], &Default::default(), 1.0));
        if let Some(Err(e)) = r {
            self.lost(e);
        }
    }
    fn hide(&mut self) {
        (self.phase, self.next) = (Phase::Hidden, None);
        self.blank();
        unsafe {
            // Un bouton encore tenu garderait la souris pour nous, même invisible.
            let _ = ReleaseCapture();
            let _ = ShowWindow(self.h, SW_HIDE);
        }
        self.left = Some(Instant::now());
        dessus::look();
    }

    fn hear(&mut self, w: Word) -> bool {
        let scale = self.spot.map_or(1.0, |s| s.scale);
        let at = |x: i32, y: i32| pos2(x as f32 / scale, y as f32 / scale);
        match w {
            Word::Stop => return false,
            Word::Asked(what, n) => {
                // S'il met trop longtemps à le savoir, Windows s'en est chargé entre-temps.
                let theirs = what == 0 && !self.is_seen() && touche::is_theirs_open();
                if !touche::LINE.take(n) {
                    return true;
                }
                #[cfg(feature = "essai")]
                (self.asked = Some(Instant::now()));
                match what {
                    // Le clic droit garde le menu de Windows, celui de Windows + X.
                    2 => {
                        self.close(false, false);
                        touche::theirs(true);
                    }
                    // Celui de Windows est déjà là : la touche le referme.
                    0 if theirs => touche::theirs(false),
                    _ if self.is_seen() => self.close(true, false),
                    // Ce clic a peut-être déjà fermé le menu, en passant devant lui.
                    1 if self.closed.is_some_and(|c| c.elapsed() < Duration::from_millis(500)) => {}
                    _ => self.open(what == 0),
                }
            }
            Word::Soon => {
                // À peine fermé, il est encore sur la photo.
                if self.phase == Phase::Hidden && self.left.is_none_or(|l| l.elapsed() > Duration::from_millis(250)) {
                    let r = spot().place;
                    self.camera.shoot(r, soft(r));
                }
            }
            Word::News => {
                if self.is_seen() {
                    self.next = Some(Instant::now());
                } else if self.warm.is_none_or(|w| w.elapsed() < Duration::from_secs(60)) {
                    // Les applications arrivent : leurs images sont préparées dès maintenant.
                    self.warm.get_or_insert_with(Instant::now);
                    self.next.get_or_insert(Instant::now() + Duration::from_millis(400));
                }
            }
            // Déjà revenu devant : c'est une vieille nouvelle.
            Word::Away if unsafe { GetForegroundWindow() } == self.h => {}
            Word::Away if self.is_dropped() => {
                #[cfg(feature = "essai")]
                println!("        le jeu s'est réduit : le menu repasse devant");
                front(self.h, false, false);
            }
            Word::Away => match self.phase {
                Phase::Leaving(_) => self.hide(),
                _ => {
                    #[cfg(feature = "essai")]
                    if self.is_seen() {
                        let (mut b, front) = ([0u16; 64], unsafe { GetForegroundWindow() });
                        let n = unsafe { GetClassNameW(front, &mut b) }.max(0) as usize;
                        println!("        refermé : « {} » est passé devant", String::from_utf16_lossy(&b[..n]));
                    }
                    self.close(false, false)
                }
            },
            Word::Shut => self.close(true, false),
            // Un jeu qui perd la main rend à l'écran sa taille d'avant : le menu reste, à sa nouvelle place.
            Word::Resized if self.is_seen() => {
                self.stand(spot());
                self.next = Some(Instant::now());
            }
            Word::Resized => {}
            Word::Launched => {}
            _ if !self.is_seen() => {}
            Word::Move(x, y) => self.tell(Event::PointerMoved(at(x, y))),
            Word::Button(b, down, x, y) => {
                let q = at(x, y);
                if down && !self.panel().contains(q) {
                    self.pass(b);
                } else {
                    self.tell(Event::PointerMoved(q));
                    self.tell(Event::PointerButton { pos: q, button: b, pressed: down, modifiers: Modifiers::NONE });
                }
            }
            Word::Wheel(by) => self.tell(Event::MouseWheel { unit: MouseWheelUnit::Line, source: MouseWheelSource::Wheel, delta: vec2(0.0, by), phase: TouchPhase::Move, modifiers: Modifiers::NONE }),
            Word::Gone => self.tell(Event::PointerGone),
            Word::Letter(c) => self.tell(Event::Text(c.to_string())),
            Word::Press(k, down, again) => {
                let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) } < 0;
                let ctrl = held(VK_CONTROL);
                self.tell(Event::Key { key: k, physical_key: None, pressed: down, repeat: again, modifiers: Modifiers { ctrl, command: ctrl, shift: held(VK_SHIFT), alt: held(VK_MENU), mac_cmd: false } });
            }
        }
        true
    }
    fn tell(&mut self, e: Event) {
        self.events.push(e);
        self.next = Some(Instant::now());
    }
    fn panel(&self) -> Rect {
        let s = self.menu.stage;
        Rect::from_min_size(pos2(s.left, s.top), SIZE)
    }
    /// Un clic juste à côté du panneau, dans son ombre : le menu s'en va, et le clic sera refait sur ce qu'il y a dessous.
    fn pass(&mut self, b: PointerButton) {
        self.hide();
        (self.closed, self.passing) = (Some(Instant::now()), Some((b, Instant::now())));
        self.next = Some(Instant::now());
    }
    /// Refait ce clic, une fois le bouton relâché : ainsi, il ne reste jamais enfoncé. `false` : rien à refaire.
    fn click_again(&mut self) -> bool {
        let Some((b, since)) = self.passing else { return false };
        let right = (b == PointerButton::Secondary) != unsafe { GetSystemMetrics(SM_SWAPBUTTON) != 0 };
        if unsafe { GetAsyncKeyState(if right { VK_RBUTTON } else { VK_LBUTTON }.0 as i32) } < 0 {
            // Encore tenu. Longtemps, ce n'est plus un clic.
            self.passing = self.passing.filter(|_| since.elapsed() < Duration::from_millis(900));
            self.next = Some(Instant::now() + Duration::from_millis(8));
            return true;
        }
        self.passing = None;
        let one = |f| INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: f, ..Default::default() } } };
        let (down, up) = if right { (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP) } else { (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP) };
        unsafe { SendInput(&[one(down), one(up)], std::mem::size_of::<INPUT>() as i32) };
        true
    }

    /// Quand dessiner la prochaine image. `None` : quand quelque chose arrivera.
    fn due(&self) -> Option<Duration> {
        self.next.map(|n| n.saturating_duration_since(Instant::now()))
    }

    fn draw(&mut self) {
        self.next = None;
        if self.click_again() {
            return;
        }
        if self.canvas.is_none() {
            return self.build();
        }
        // Sans les touches, un menu ne sert à rien, et ne saurait pas quand se fermer.
        if self.is_seen() && unsafe { GetForegroundWindow() } != self.h {
            if self.opened.elapsed() > Duration::from_millis(400) {
                self.close(false, false);
            } else {
                front(self.h, false, veille::is_full());
            }
        }
        let part = |t: Instant, all: Duration| (t.elapsed().as_secs_f32() / all.as_secs_f32()).min(1.0);
        match self.phase {
            // Rien à montrer : c'est la préparation des images.
            Phase::Hidden => self.warm_up(),
            Phase::Open => self.draw_at(1.0),
            Phase::Opening(t) => {
                let k = part(t, OPENING);
                self.draw_at(k);
                if self.phase == Phase::Opening(t) {
                    if k >= 1.0 {
                        self.phase = Phase::Open;
                        #[cfg(feature = "essai")]
                        println!("        entièrement ouvert {:.0?} après, en {} images", self.opened.elapsed(), std::mem::take(&mut SEEN.lock().2).len());
                    }
                    self.next = Some(Instant::now());
                }
            }
            Phase::Closing(t, launch) => {
                let k = part(t, CLOSING);
                if k < 1.0 {
                    self.draw_at(1.0 - k);
                    self.next = Some(Instant::now());
                } else if launch && unsafe { GetForegroundWindow() } == self.h {
                    // Encore devant, mais loin des écrans : la nouvelle fenêtre prendra la place.
                    self.blank();
                    unsafe {
                        let _ = SetWindowPos(self.h, None, -32000, -32000, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
                    }
                    self.phase = Phase::Leaving(Instant::now());
                    self.next = Some(Instant::now() + Duration::from_millis(1500));
                } else {
                    self.hide();
                }
            }
            Phase::Leaving(_) => self.hide(),
        }
    }

    fn draw_at(&mut self, shown: f32) {
        if self.fonts != polices::version() {
            self.fonts = polices::version();
            self.ctx.set_fonts(polices::all());
        }
        let Some(s) = self.spot else { return };
        #[cfg(feature = "essai")]
        let begun = Instant::now();
        let size = vec2((s.place.right - s.place.left) as f32, (s.place.bottom - s.place.top) as f32) / s.scale;
        let mut raw = egui::RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), max_texture_side: Some(8192), time: Some(self.birth.elapsed().as_secs_f64()), focused: true, events: std::mem::take(&mut self.events), ..Default::default() };
        raw.viewports.entry(ViewportId::ROOT).or_default().native_pixels_per_point = Some(s.scale);
        let (now, mut acts) = (moment(), vec![]);
        let mut out = {
            let stock = BOARD.stock.lock();
            let menu = &mut self.menu;
            self.ctx.run_ui(raw, |ui| acts = menu.show(ui, &stock, &now, shown))
        };
        let wait = out.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |v| v.repaint_delay);
        let shapes = self.ctx.tessellate(out.shapes, out.pixels_per_point);
        #[cfg(feature = "essai")]
        let ready = Instant::now();
        let r = self.canvas.as_mut().map(|c| c.paint(&shapes, &out.textures_delta, out.pixels_per_point));
        out.textures_delta.clear();
        if let Some(Err(e)) = r {
            return self.lost(e);
        }
        if self.is_seen() && wait < Duration::from_secs(60) {
            self.next = Some(Instant::now() + wait);
        }
        #[cfg(feature = "essai")]
        {
            let mut s = SEEN.lock();
            s.0 = format!("montré={:.0} {}", shown * 100.0, self.menu.describe());
            s.2.push((begun, begun.elapsed().as_secs_f32() * 1000.0));
            if begun.elapsed() > Duration::from_millis(60) {
                println!("        image lente, à {shown:.2} : préparation {:.0?}, dessin {:.0?}", ready - begun, ready.elapsed());
            }
        }
        acts.into_iter().for_each(|a| self.act(a));
    }

    /// Retient un réglage. Le disque peut prendre son temps : le menu ne l'attend pas.
    fn keep(&self, f: impl FnOnce(&mut Config)) {
        f(&mut self.shared.config.lock());
        let s = self.shared.clone();
        std::thread::spawn(move || s.config.lock().save());
    }

    fn act(&mut self, a: Act) {
        if !self.is_seen() {
            return;
        }
        match a {
            Act::Close => self.close(true, false),
            Act::Open(id, admin) => {
                self.close(false, true);
                // Une page, un réglage ou un document ne sont pas des applications : ils ne comptent pas parmi les dernières utilisées.
                if if is_path(&id) { is_program(&id) } else { !id.starts_with("https://") && reglages::name(&id).is_none() } {
                    let one = (id.clone(), unix());
                    self.keep(|c| {
                        c.used.retain(|u| u.0 != one.0);
                        c.used.insert(0, one.clone());
                        c.used.truncate(16);
                    });
                    let mut b = BOARD.stock.lock();
                    b.adopt(&one.0);
                    b.recent.retain(|r| r.0 != one.0);
                    b.recent.insert(0, one);
                }
                std::thread::spawn(move || unsafe {
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE);
                    let _ = AllowSetForegroundWindow(ASFW_ANY);
                    if !applis::launch(&id, admin) {
                        crate::journal!("menu Démarrer : une application n'a pas pu s'ouvrir");
                    }
                    post(LAUNCHED, 0);
                });
            }
            Act::Find(t) => self.disks.find(t),
            Act::Show(path) => {
                self.close(false, true);
                let _ = unsafe { AllowSetForegroundWindow(ASFW_ANY) };
                applis::show(&path);
            }
            Act::Pins(v) => {
                {
                    let mut b = BOARD.stock.lock();
                    v.iter().for_each(|id| b.adopt(id));
                    b.pins = v.clone();
                }
                self.keep(|c| c.pins = Some(v));
            }
            Act::Music(n) => {
                super::musique::press(n);
                if n == 4 {
                    self.close(false, true);
                }
            }
            Act::Rest => {
                self.close(true, false);
                economiseur::start(false);
            }
            Act::Power(p) => {
                self.close(true, false);
                std::thread::spawn(move || {
                    // Le temps que le menu s'efface.
                    std::thread::sleep(CLOSING * 2);
                    if let Err(e) = arret::go(p) {
                        crate::journal!("arrêt : {e:#}");
                        if !cfg!(feature = "essai") {
                            zone::say(&format!("Windows n'a pas voulu : {e}."));
                        }
                    }
                });
            }
            Act::Seek(t) => drop(self.sky.send(Sky::Seek(t))),
            Act::City(c) => {
                {
                    let mut b = BOARD.stock.lock();
                    (b.city, b.weather) = (Some(c.name.clone()), None);
                }
                self.keep(|s| s.city = Some(c));
                let _ = self.sky.send(Sky::Now);
            }
        }
    }
}

/// Le menu, tant qu'on le garde. Lâché, celui de Windows revient.
pub struct StartMenu {
    over: Arc<AtomicBool>,
    gone: Receiver<()>,
}

impl StartMenu {
    pub fn start(shared: Arc<Shared>) -> StartMenu {
        let (left, gone) = channel();
        let over = Arc::new(AtomicBool::new(false));
        let o = over.clone();
        std::thread::spawn(move || {
            // S'il tombe, Windows reprend la main aussitôt, et il se relève : trois fois, pas plus.
            for _ in 0..3 {
                let s = shared.clone();
                if std::panic::catch_unwind(AssertUnwindSafe(|| run(s))).is_ok() || o.load(Relaxed) {
                    break;
                }
                crate::journal!("le menu Démarrer est tombé");
                std::thread::sleep(Duration::from_secs(2));
            }
            let _ = left.send(());
        });
        StartMenu { over, gone }
    }
}
impl Drop for StartMenu {
    fn drop(&mut self) {
        self.over.store(true, Relaxed);
        post(STOP, 0);
        let _ = self.gone.recv_timeout(Duration::from_secs(2));
    }
}

fn run(shared: Arc<Shared>) {
    // Ce fil travaille très peu, mais quand on l'appelle, il passe avant les autres.
    let _ = unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
    let window = match unsafe { open_window() } {
        Ok(h) => Window(h),
        Err(e) => return crate::journal!("menu Démarrer : {e:#}"),
    };
    let h = window.0;
    {
        let c = shared.config.lock();
        let mut b = BOARD.stock.lock();
        *b = Stock { pins: c.pins.clone().unwrap_or_default(), recent: c.used.clone(), city: c.city.as_ref().map(|c| c.name.clone()), sleep: arret::can_sleep(), song: b.song.take(), wide: c.find, ..Default::default() };
    }
    let (work, jobs) = channel();
    let (sky, asked) = channel();
    let (s, t) = (shared.clone(), shared.clone());
    std::thread::spawn(move || keep_apps(s, jobs));
    std::thread::spawn(move || keep_sky(t, asked));
    // De quoi montrer dès la première ouverture.
    let _ = work.send(Work::Look);
    let _ = sky.send(Sky::Now);
    touche::reserve(h);
    let disks = partout::Seeker::start(shared.clone());
    let mut f = Face::new(h, shared, work, sky, disks);
    let deaf = clavier::Deaf(&touche::LINE);
    // Le dernier : à partir de là, on peut lui parler.
    BOARD.window.store(h.0 as isize, Relaxed);
    post(NEWS, 0);
    crate::journal!("menu Démarrer prêt");
    'life: loop {
        #[cfg(feature = "essai")]
        if FALL.swap(false, Relaxed) {
            panic!("tombé exprès, pour l'essai");
        }
        // Si ce fil se fige quelque part, cela se verra : la touche Windows retourne alors à Windows.
        touche::LINE.work(true);
        let mut m = MSG::default();
        unsafe {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        for w in INBOX.with(|i| std::mem::take(&mut *i.borrow_mut())) {
            if !f.hear(w) {
                break 'life;
            }
        }
        if INBOX.with(|i| !i.borrow().is_empty()) {
            continue;
        }
        // Dessiner, dès que l'écran a pris l'image d'avant. En attendant, les gestes sont écoutés.
        let now = f.due().is_some_and(|d| d.is_zero());
        if now && (std::mem::take(&mut f.slot) || f.wait(0)) {
            f.draw();
            continue;
        }
        let (signal, ms) = match f.due() {
            None => (None, INFINITE),
            Some(_) if now => (f.canvas.as_ref().map(|c| c.signal()), 250),
            Some(d) => (None, d.as_millis().clamp(1, 60_000) as u32),
        };
        touche::LINE.work(false);
        let r = unsafe { MsgWaitForMultipleObjectsEx(signal.as_ref().map(std::slice::from_ref), ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
        // Le signal est venu, ou il tarde trop : on dessine quand même.
        f.slot = now && (r == WAIT_TIMEOUT || signal.is_some() && r == WAIT_OBJECT_0);
    }
    drop(deaf);
    drop(f);
    drop(window);
}

// ---------------- Les applications ----------------

enum Work {
    /// Le menu s'ouvre : y a-t-il du nouveau ?
    Look,
}

/// Tient la liste des applications à jour, sans jamais faire attendre le menu.
fn keep_apps(shared: Arc<Shared>, jobs: Receiver<Work>) {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // Jamais en basse priorité : sur un PC à fond, ce fil resterait en pause des secondes en tenant la liste, et le menu l'attendrait.
    let mut last: Option<Instant> = None;
    let mut told = false;
    // À l'ouverture de Windows, tout n'est pas encore là : on regarde de nouveau une minute plus tard, puis à chaque ouverture du menu.
    let mut again = Some(Duration::from_secs(60));
    loop {
        let wait = if last.is_none() && told { Some(Duration::from_secs(3)) } else if last.is_some() { again.take() } else { None };
        match wait.map_or_else(|| jobs.recv().map_err(|_| RecvTimeoutError::Disconnected), |w| jobs.recv_timeout(w)) {
            Err(RecvTimeoutError::Disconnected) => return,
            _ => while jobs.try_recv().is_ok() {},
        }
        // Un titre japonais, par exemple, demande une police de plus.
        let (song, had) = (BOARD.stock.lock().song.as_ref().map(|s| format!("{} {}", s.title, s.artist)), polices::version());
        song.iter().for_each(|s| polices::prepare(s));
        if polices::version() != had {
            post(NEWS, 0);
        }
        // D'abord ce qui change le plus souvent, avec la liste déjà connue.
        if last.is_some() {
            recall(&shared);
        }
        if last.is_some_and(|l| l.elapsed() < Duration::from_secs(20)) {
            continue;
        }
        let first = last.is_none();
        let found = match applis::all() {
            Ok(f) => f,
            Err(e) => {
                if !std::mem::replace(&mut told, true) {
                    crate::journal!("menu Démarrer : {e:#}");
                }
                continue;
            }
        };
        last = Some(Instant::now());
        *partout::KNOWN.lock() = Some(found.iter().filter_map(|f| Some((f.target.as_ref()?.to_lowercase(), f.id.clone()))).collect());
        // Celles déjà connues gardent leur image.
        change(|s| {
            let old = std::mem::take(&mut s.apps);
            s.apps = found.iter().map(|f| {
                let icon = old.iter().find(|o| o.id == f.id).and_then(|o| o.icon.clone());
                crate::menu::App { icon, ..f.app() }
            }).collect();
        });
        recall(&shared);
        if first && shared.config.lock().pins.is_none() {
            // Rien d'épinglé ici pour l'instant : l'essentiel, puis ce que la personne avait dans le menu de Windows.
            let (apps, recent) = {
                let b = BOARD.stock.lock();
                (b.apps.clone(), b.recent.clone())
            };
            change(|s| s.pins = applis::usual(&apps, &recent));
            let s = shared.clone();
            std::thread::spawn(move || {
                let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
                let pins = match applis::pinned(&apps) {
                    Ok(p) if p.len() > 1 => p,
                    r => {
                        crate::journal!("épinglées de Windows : {}", r.err().map_or("aucune".into(), |e| format!("{e:#}")));
                        BOARD.stock.lock().pins.clone()
                    }
                };
                let mut c = s.config.lock();
                // La personne a pu ranger les siennes entre-temps.
                if c.pins.is_none() {
                    c.pins = Some(pins.clone());
                    c.save();
                    drop(c);
                    change(|s| s.pins = pins);
                }
            });
        }
        // Les images : les épinglées, les dernières utilisées, puis toutes les autres.
        let turn = {
            let b = BOARD.stock.lock();
            let place = |id: &str| b.pins.iter().chain(b.recent.iter().map(|r| &r.0)).position(|p| p == id).unwrap_or(usize::MAX);
            let mut v: Vec<(usize, &applis::Found)> = found.iter().filter(|f| b.apps.iter().any(|a| a.id == f.id && a.icon.is_none())).map(|f| (place(&f.id), f)).collect();
            v.sort_by_key(|(p, _)| *p);
            v.into_iter().map(|(_, f)| f).collect::<Vec<_>>()
        };
        for f in turn {
            if let Some(i) = f.icon().map(Arc::new) {
                change(|s| {
                    if let Some(a) = s.apps.iter_mut().find(|a| a.id == f.id) {
                        a.icon = Some(i);
                    }
                });
            }
        }
    }
}

/// Les dernières utilisées : ce que note Windows, et ce qui a été ouvert d'ici.
fn recall(shared: &Shared) {
    let apps = BOARD.stock.lock().apps.clone();
    let mut v = applis::recent(&apps);
    v.extend(shared.config.lock().used.iter().cloned());
    v.sort_by_key(|(_, t)| std::cmp::Reverse(*t));
    let mut seen = std::collections::HashSet::new();
    v.retain(|(id, _)| seen.insert(id.clone()));
    v.truncate(40);
    // Un logiciel effacé depuis ne se montre pas. Seules les premières se voient : inutile de réveiller un disque pour les autres.
    let mut left = 8;
    v.retain(|(id, _)| {
        if !is_path(id) {
            return true;
        }
        left -= 1;
        left >= 0 && partout::exists(id)
    });
    // Ce que Windows ne compte pas parmi ses applications : un logiciel posé dans un dossier, ou un fichier épinglé.
    let (pins, had): (Vec<String>, Vec<String>) = {
        let b = BOARD.stock.lock();
        (b.pins.clone(), b.extra.iter().map(|a| a.id.clone()).collect())
    };
    let mine: Vec<&String> = pins.iter().chain(v.iter().take(10).map(|r| &r.0)).filter(|id| is_path(id) || reglages::name(id).is_some()).collect();
    let new: Vec<App> = mine
        .iter()
        .filter(|id| is_path(id) && !had.contains(id) && partout::exists(id))
        .map(|id| {
            let file = id.trim_end_matches('\\').rsplit('\\').next().unwrap_or(id);
            App::new(id.to_string(), shown(file).into(), partout::icon(id).map(Arc::new))
        })
        .collect();
    // Effacé depuis, il disparaît du menu, comme une application désinstallée.
    let gone: Vec<&String> = had.iter().filter(|id| is_path(id) && !partout::exists(id)).collect();
    change(|s| {
        s.extra.retain(|a| !gone.contains(&&a.id));
        s.extra.extend(new.into_iter().filter(|n| !had.contains(&n.id)));
        mine.iter().filter(|id| !is_path(id)).for_each(|id| s.adopt(id));
        s.recent = v.clone();
    });
}

// ---------------- La météo ----------------

enum Sky {
    /// Le menu s'ouvre : quel temps fait-il ?
    Now,
    /// Des villes de ce nom.
    Seek(String),
}

fn keep_sky(shared: Arc<Shared>, asked: Receiver<Sky>) {
    let mut last: Option<(meteo::City, Instant)> = None;
    let mut told = false;
    while let Ok(mut what) = asked.recv() {
        // Le nom d'une ville se tape vite : seule la dernière demande compte.
        while let Ok(w) = asked.try_recv() {
            what = w;
        }
        match what {
            Sky::Seek(name) => {
                let found = reseau::get(&meteo::search(&name), 200_000).map(|b| meteo::cities(&b)).map_err(|e| crate::journal!("recherche d'une ville : {e:#}")).ok();
                change(|s| s.towns = Some(Towns { asked: name, found }));
            }
            Sky::Now => {
                let Some(c) = shared.config.lock().city.clone() else { continue };
                // Encore fraîche, et toujours affichée : la même ville a pu être choisie de nouveau.
                if last.as_ref().is_some_and(|(o, t)| *o == c && t.elapsed() < Duration::from_secs(900)) && BOARD.stock.lock().weather.is_some() {
                    continue;
                }
                // Une météo de ce matin ne vaut plus rien ce soir.
                if last.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(3 * 3600)) {
                    change(|s| s.weather = None);
                }
                match reseau::get(&meteo::address(&c), 200_000).map(|b| meteo::read(&b)) {
                    Ok(Some(w)) => {
                        last = Some((c, Instant::now()));
                        change(|s| (s.weather, s.offline) = (Some(w), false));
                    }
                    r => {
                        if !std::mem::replace(&mut told, true) {
                            crate::journal!("météo : {}", r.err().map_or("réponse illisible".into(), |e| format!("{e:#}")));
                        }
                        change(|s| s.offline = true);
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const fn r(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT { left, top, right, bottom }
    }

    #[test]
    fn stands_just_above_the_bar() {
        let s = place(r(0, 0, 1920, 1080), r(0, 0, 1920, 1032), 1.0, false, false);
        // Le panneau est au milieu, à douze pixels de la barre, et la fenêtre s'arrête juste avant elle.
        assert_eq!((s.place, s.stage.left, s.stage.top, s.scale), (r(592, 406, 1328, 1032), 48.0, 48.0, 1.0));
        let left = place(r(0, 0, 1920, 1080), r(0, 0, 1920, 1032), 1.0, false, true);
        assert_eq!((left.place.left, left.stage.left), (0, 12.0));
        // Sur le deuxième écran, et avec une barre qui se cache.
        let s = place(r(1920, 0, 3840, 1080), r(1920, 0, 3840, 1080), 1.0, true, false);
        assert_eq!(s.place, r(2512, 406, 3248, 1032));
        // Une barre en haut : il arrive d'en haut.
        let s = place(r(0, 0, 1920, 1080), r(0, 48, 1920, 1080), 1.0, false, false);
        assert_eq!((s.place.top, s.stage.top, s.stage.from), (48, 12.0, vec2(0.0, -GAP)));
    }

    #[test]
    fn always_fits() {
        for (w, h, dpi) in [(1366, 768, 1.25), (1920, 1080, 1.75), (1280, 720, 1.5), (3840, 2160, 1.5), (1024, 768, 1.0)] {
            let bar = (48.0 * dpi) as i32;
            let s = place(r(0, 0, w, h), r(0, 0, w, h - bar), dpi, false, false);
            let (wide, high) = ((s.place.right - s.place.left) as f32 / s.scale, (s.place.bottom - s.place.top) as f32 / s.scale);
            assert!(s.stage.left >= 0.0 && s.stage.top >= 0.0 && s.stage.left + SIZE.x <= wide + 0.5 && s.stage.top + SIZE.y <= high + 0.5, "{w}x{h} {dpi}");
            assert!(s.place.bottom <= h - bar && s.place.top >= 0);
        }
    }
}

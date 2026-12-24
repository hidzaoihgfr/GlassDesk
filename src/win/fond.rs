//! Le fond d'écran animé : une fenêtre par écran, posée derrière les icônes du bureau.
//!
//! Tout se passe dans un seul fil, qui ne doit jamais traîner : ses fenêtres vivent dans celle de l'explorateur, et un
//! retard gèlerait le bureau. Ce qui est long (ouvrir une image) se fait donc à côté.
use super::bureau::{self, Place};
use super::carte::{Gpu, Layer, Moment};
use super::veille::{self, View};
use super::video::{Player, Step};
use crate::app::Status;
use crate::fonds::{self, What};
use anyhow::{Context, Result};
use parking_lot::Mutex;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, sync_channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, BOOL};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::{ID3D11PixelShader, ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::{IDXGISwapChain1, DXGI_PRESENT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub enum Order {
    Show(Option<What>),
    /// Sur tous les écrans, ou seulement le principal.
    Everywhere(bool),
    /// Pause demandée à la main.
    Hold(bool),
    /// L'explorateur a redémarré, ou les écrans ont changé.
    Desk,
    Quit,
}

/// Copie en petit de ce que montre le bureau, pour la fenêtre de GlassDesk.
#[derive(Default)]
pub struct Mirror {
    /// Numéro de l'image, et l'image : rouge, vert, bleu, transparence.
    pub image: Mutex<Option<(u64, [usize; 2], Vec<u8>)>>,
}
const SMALL: u32 = 640;

/// Ce que les essais mesurent.
#[derive(Default)]
#[cfg_attr(not(feature = "essai"), allow(dead_code))]
pub struct Counts {
    pub images: std::sync::atomic::AtomicU64,
    pub screens: std::sync::atomic::AtomicU64,
}

pub struct Engine {
    tell: Sender<Order>,
    thread: u32,
    join: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub status: Arc<Mutex<Status>>,
    #[cfg_attr(not(feature = "essai"), allow(dead_code))]
    pub counts: Arc<Counts>,
    pub mirror: Arc<Mirror>,
}

impl Engine {
    pub fn start() -> Engine {
        let (tell, orders) = channel();
        let (id, got) = channel();
        let (status, counts) = (Arc::new(Mutex::new(Status::Off)), Arc::new(Counts::default()));
        let mirror = Arc::new(Mirror::default());
        let (s, c, m) = (status.clone(), counts.clone(), mirror.clone());
        let join = std::thread::spawn(move || {
            let _ = id.send(unsafe { GetCurrentThreadId() });
            run(orders, s, c, m);
        });
        Engine { tell, thread: got.recv().unwrap_or(0), join: Mutex::new(Some(join)), status, counts, mirror }
    }
    pub fn order(&self, o: Order) {
        let _ = self.tell.send(o);
        // Il dort peut-être : ce message vide le réveille.
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_NULL, WPARAM(0), LPARAM(0));
        }
    }
}
impl Engine {
    /// Retire le fond. Attend que ce soit fait, mais pas plus de trois secondes.
    pub fn close(&self) {
        self.order(Order::Quit);
        if let Some(j) = self.join.lock().take() {
            let until = Instant::now() + Duration::from_secs(3);
            while !j.is_finished() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

// ---------------- Ce qui est montré ----------------

struct Frame {
    pixels: Vec<u8>,
    lasts: Duration,
}
struct Loaded {
    size: (u32, u32),
    first: Frame,
    /// Les images suivantes d'un fichier animé.
    more: Option<Receiver<Frame>>,
}

enum Content {
    Scene { program: ID3D11PixelShader, most: u32 },
    Loading(Receiver<Result<Loaded>>),
    Picture { layer: Layer, more: Option<Receiver<Frame>>, due: Instant },
    Video(Player),
    /// Vidéo refermée pendant un jeu, pour rendre sa mémoire. Elle reprendra ici.
    Asleep(f64),
}

/// Bleu et rouge changent de place : c'est l'ordre des écrans.
fn swap(mut p: Vec<u8>) -> Vec<u8> {
    p.chunks_exact_mut(4).for_each(|c| c.swap(0, 2));
    p
}

/// Ouvre une image, animée ou non, dans son propre fil.
fn load(file: PathBuf) -> Receiver<Result<Loaded>> {
    use image::{codecs, AnimationDecoder, ImageDecoder, ImageFormat};
    let (ok, got) = channel();
    std::thread::spawn(move || {
        let open = || -> Result<std::io::BufReader<std::fs::File>> { Ok(std::io::BufReader::new(std::fs::File::open(&file).context("l'image n'est plus là")?)) };
        // Un fichier animé se lit au fur et à mesure : entier, il remplirait la mémoire.
        let frames = |k: ImageFormat| -> Result<Option<image::Frames<'static>>> {
            Ok(match k {
                ImageFormat::Gif => Some(codecs::gif::GifDecoder::new(open()?)?.into_frames()),
                ImageFormat::WebP => {
                    let d = codecs::webp::WebPDecoder::new(open()?)?;
                    if d.has_animation() { Some(d.into_frames()) } else { None }
                }
                _ => None,
            })
        };
        let work = || -> Result<()> {
            let kind = fonds::picture(&file).context("ce fichier n'est pas une image")?;
            let Some(mut all) = frames(kind)? else {
                let mut r = image::ImageReader::new(open()?);
                r.set_format(kind);
                let mut d = r.into_decoder()?;
                // Une photo de téléphone peut être couchée.
                let turn = d.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
                let mut i = image::DynamicImage::from_decoder(d)?;
                i.apply_orientation(turn);
                if i.width() > 3840 || i.height() > 2400 {
                    i = i.resize(3840, 2400, image::imageops::FilterType::Triangle);
                }
                let size = (i.width(), i.height());
                let _ = ok.send(Ok(Loaded { size, first: Frame { pixels: swap(i.into_rgba8().into_raw()), lasts: Duration::MAX }, more: None }));
                return Ok(());
            };
            let read = |f: image::Frame| {
                let lasts = Duration::from(f.delay()).max(Duration::from_millis(20));
                let b = f.into_buffer();
                (b.dimensions(), Frame { pixels: swap(b.into_raw()), lasts })
            };
            let (size, first) = read(all.next().context("image vide")??);
            let (next, more) = sync_channel(2);
            let _ = ok.send(Ok(Loaded { size, first, more: Some(more) }));
            loop {
                for f in all {
                    if next.send(read(f?).1).is_err() {
                        return Ok(());
                    }
                }
                all = frames(kind)?.context("image vide")?;
            }
        };
        if let Err(e) = work() {
            let _ = ok.send(Err(e));
        }
    });
    got
}

// ---------------- Les écrans ----------------

struct Screen {
    window: HWND,
    all: RECT,
    work: RECT,
    chain: IDXGISwapChain1,
    target: ID3D11RenderTargetView,
    /// Une scène exigeante est dessinée plus petite, puis agrandie.
    small: Option<(Layer, ID3D11RenderTargetView)>,
    /// Ce qui était montré juste avant, pour passer de l'un à l'autre en douceur.
    old: Option<Layer>,
    fade: f32,
    mouse: [f32; 2],
    /// Écran d'un autre PC (Écho) : l'image y reste fixe, sinon elle occuperait le réseau en permanence.
    fixed: bool,
    shown: bool,
}
impl Screen {
    fn size(&self) -> (u32, u32) {
        ((self.all.right - self.all.left) as u32, (self.all.bottom - self.all.top) as u32)
    }
}
impl Drop for Screen {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.window);
        }
    }
}

struct Monitor {
    all: RECT,
    work: RECT,
    main: bool,
    fixed: bool,
}

fn monitors() -> Vec<Monitor> {
    unsafe extern "system" fn each(m: HMONITOR, _: HDC, _: *mut RECT, at: LPARAM) -> BOOL {
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(m, &mut i as *mut _ as *mut MONITORINFO).as_bool() {
            let mut d = DISPLAY_DEVICEW { cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32, ..Default::default() };
            let mut n = 0;
            let mut fixed = false;
            // La carte qui porte cet écran : celle d'Écho n'en est pas une vraie.
            while EnumDisplayDevicesW(None, n, &mut d, 0).as_bool() {
                if d.DeviceName == i.szDevice {
                    fixed = super::text(&d.DeviceID).contains("MttVDD") || super::text(&d.DeviceString).contains("Virtual Display");
                }
                n += 1;
            }
            (*(at.0 as *mut Vec<Monitor>)).push(Monitor { all: i.monitorInfo.rcMonitor, work: i.monitorInfo.rcWork, main: i.monitorInfo.dwFlags & 1 != 0, fixed });
        }
        true.into()
    }
    let mut v: Vec<Monitor> = vec![];
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(each), LPARAM(&mut v as *mut _ as isize));
    }
    v
}

unsafe extern "system" fn on_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_PAINT => {
            let _ = ValidateRect(Some(h), None);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

fn window() -> Result<HWND> {
    unsafe {
        let me = GetModuleHandleW(None)?;
        let c = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.into(), lpszClassName: w!("GlassDeskFond"), ..Default::default() };
        RegisterClassW(&c);
        Ok(CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, w!("GlassDeskFond"), w!("GlassDesk"), WS_POPUP, 0, 0, 16, 16, None, None, Some(me.into()), None)?)
    }
}

// ---------------- Le fil du fond ----------------

const LOOK: Duration = Duration::from_millis(400);
/// Durée du passage d'un fond à l'autre.
const FADE: f32 = 0.9;
/// Au-delà, le temps d'une scène repart du début : les nombres de la carte graphique perdraient en précision.
const LONG: f64 = 4.0 * 3600.0;

struct Show {
    gpu: Option<Gpu>,
    what: Option<What>,
    everywhere: bool,
    hold: bool,
    place: Option<Place>,
    screens: Vec<Screen>,
    content: Option<Content>,
    view: View,
    looked: Option<Instant>,
    checked: Instant,
    clock: f64,
    last: Instant,
    /// Tout le monde est caché depuis ce moment.
    idle: Option<Instant>,
    /// Redessiner même si rien ne bouge.
    fresh: bool,
    status: Arc<Mutex<Status>>,
    counts: Arc<Counts>,
    mirror: Arc<Mirror>,
    /// Où l'image du miroir est dessinée, puis lue. La dernière date de ce moment.
    glass: Option<(Layer, ID3D11RenderTargetView, ID3D11Texture2D)>,
    reflected: Instant,
}

fn run(orders: Receiver<Order>, status: Arc<Mutex<Status>>, counts: Arc<Counts>, mirror: Arc<Mirror>) {
    if let Err(e) = super::init_thread() {
        crate::journal!("fond : {e:#}");
    }
    let timer = unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0)).ok()
    };
    let now = Instant::now();
    let mut s = Show { gpu: None, what: None, everywhere: true, hold: false, place: None, screens: vec![], content: None, view: View::default(), looked: None, checked: now, clock: 20.0, last: now, idle: None, fresh: true, status, counts, mirror, glass: None, reflected: now };
    let mut told = String::new();
    loop {
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
        }
        loop {
            match orders.try_recv() {
                Ok(Order::Show(w)) => s.show(w),
                Ok(Order::Everywhere(on)) => {
                    if std::mem::replace(&mut s.everywhere, on) != on {
                        s.screens.clear();
                    }
                }
                Ok(Order::Hold(on)) => {
                    s.hold = on;
                    s.looked = None;
                }
                Ok(Order::Desk) => {
                    s.screens.clear();
                    s.place = None;
                }
                Ok(Order::Quit) | Err(TryRecvError::Disconnected) => return,
                Err(TryRecvError::Empty) => break,
            }
        }
        let wait = match s.tick() {
            Ok(d) => {
                told.clear();
                d
            }
            Err(e) => {
                let t = format!("{e:#}");
                if t != told {
                    crate::journal!("fond : {t}");
                    told = t;
                }
                // La carte graphique a été réinitialisée, ou l'explorateur redémarre : on repart de rien.
                if s.gpu.as_ref().is_some_and(|g| !g.is_alive()) {
                    s.forget();
                }
                s.screens.clear();
                s.place = None;
                Duration::from_millis(1500)
            }
        };
        unsafe {
            if let Some(t) = timer {
                let _ = SetWaitableTimer(t, &-(wait.as_nanos() as i64 / 100).max(1), 0, None, None, false);
                MsgWaitForMultipleObjectsEx(Some(&[t]), 1000, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            } else {
                MsgWaitForMultipleObjectsEx(None, wait.as_millis() as u32, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            }
        }
    }
}

impl Show {
    fn say(&self, s: Status) {
        let mut now = self.status.lock();
        if *now != s {
            *now = s;
            crate::ui::wake();
        }
    }

    /// Oublie tout ce qui vit sur la carte graphique.
    fn forget(&mut self) {
        self.screens.clear();
        self.content = None;
        self.glass = None;
        self.gpu = None;
        *self.mirror.image.lock() = None;
    }

    fn show(&mut self, what: Option<What>) {
        if what == self.what && self.content.is_some() {
            return;
        }
        // Garder l'image actuelle, pour passer doucement à la suivante.
        if what.is_some() {
            for i in 0..self.screens.len() {
                if let Ok(Some(l)) = self.snapshot(i) {
                    self.screens[i].old = Some(l);
                    self.screens[i].fade = 0.0;
                }
            }
        }
        self.content = None;
        self.what = what;
        self.fresh = true;
        self.looked = None;
    }

    fn snapshot(&self, i: usize) -> Result<Option<Layer>> {
        let (Some(g), Some(_)) = (&self.gpu, &self.content) else { return Ok(None) };
        let s = &self.screens[i];
        if !s.shown {
            return Ok(None);
        }
        let (w, h) = s.size();
        let l = g.layer(w, h, None)?;
        let t = g.target(&l.texture)?;
        Ok(self.paint(i, &t)?.then_some(l))
    }

    fn open(&self, g: &Gpu, what: &What) -> Result<Content> {
        Ok(match what {
            What::Scene(s) => Content::Scene { program: g.program(s.code)?, most: s.most },
            What::File(f) if fonds::picture(f).is_some() => Content::Loading(load(f.clone())),
            What::File(f) => Content::Video(Player::open(g, f)?),
        })
    }

    /// Prépare une fenêtre par écran, à la bonne place.
    fn settle(&mut self) -> Result<()> {
        let g = self.gpu.as_ref().context("carte graphique")?;
        let place = bureau::place()?;
        let mut v = vec![];
        for m in monitors().into_iter().filter(|m| self.everywhere || m.main) {
            let window = window()?;
            let (w, h) = ((m.all.right - m.all.left) as u32, (m.all.bottom - m.all.top) as u32);
            let made = || -> Result<(IDXGISwapChain1, ID3D11RenderTargetView)> {
                bureau::settle(window, place, m.all)?;
                let chain = g.chain(window, w, h)?;
                let t = g.target(&unsafe { chain.GetBuffer::<ID3D11Texture2D>(0) }?)?;
                Ok((chain, t))
            };
            match made() {
                Ok((chain, target)) => v.push(Screen { window, all: m.all, work: m.work, chain, target, small: None, old: None, fade: 1.0, mouse: [0.5, 0.5], fixed: m.fixed, shown: false }),
                Err(e) => {
                    unsafe {
                        let _ = DestroyWindow(window);
                    }
                    return Err(e);
                }
            }
        }
        self.counts.screens.store(v.len() as u64, std::sync::atomic::Ordering::Relaxed);
        crate::journal!("fond posé sur {} écran(s), par {}", v.len(), g.name);
        self.screens = v;
        self.place = Some(place);
        self.fresh = true;
        self.looked = None;
        Ok(())
    }

    /// Les fenêtres sont-elles toujours là, juste derrière les icônes ?
    fn in_place(&self) -> bool {
        let Some(p) = self.place else { return false };
        unsafe {
            self.screens.iter().all(|s| IsWindow(Some(s.window)).as_bool())
                && match p.icons {
                    Some(i) => GetWindow(i, GW_HWNDNEXT).is_ok_and(|n| self.screens.iter().any(|s| s.window == n)),
                    None => true,
                }
        }
    }

    /// Dessine le contenu. `false` : il n'y a encore rien à montrer.
    fn paint(&self, i: usize, to: &ID3D11RenderTargetView) -> Result<bool> {
        let (Some(g), Some(c)) = (&self.gpu, &self.content) else { return Ok(false) };
        let s = &self.screens[i];
        let size = s.size();
        let k = s.fade * s.fade * (3.0 - 2.0 * s.fade);
        let old = s.old.as_ref().filter(|_| k < 1.0);
        match c {
            Content::Scene { program, .. } => {
                let m = |w: u32, h: u32| Moment { size: [w as f32, h as f32], time: self.clock as f32, mouse: s.mouse, _a: 0.0, _b: [0.0; 2] };
                match &s.small {
                    Some((l, t)) => {
                        g.draw_scene(program, t, m(l.size.0, l.size.1));
                        g.draw_images(l, old, k, to, size);
                    }
                    None => g.draw_scene(program, to, m(size.0, size.1)),
                }
            }
            Content::Picture { layer, .. } => g.draw_images(layer, old, k, to, size),
            Content::Video(p) => match p.image() {
                Some(l) => g.draw_images(l, old, k, to, size),
                None => return Ok(false),
            },
            Content::Loading(_) | Content::Asleep(_) => return Ok(false),
        }
        Ok(true)
    }

    /// Une étape. Renvoie le temps à attendre avant la suivante.
    fn tick(&mut self) -> Result<Duration> {
        let now = Instant::now();
        let dt = now.duration_since(std::mem::replace(&mut self.last, now)).as_secs_f64().min(0.1);
        let Some(what) = self.what.clone() else {
            self.forget();
            self.say(Status::Off);
            return Ok(Duration::from_secs(3600));
        };
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new()?);
        }
        if self.content.is_none() {
            self.say(Status::Loading);
            match self.open(self.gpu.as_ref().context("carte graphique")?, &what) {
                Ok(c) => self.content = Some(c),
                Err(e) => return Ok(self.fail(e)),
            }
        }
        if self.screens.is_empty() {
            self.settle()?;
        } else if now.duration_since(self.checked) > Duration::from_secs(2) {
            self.checked = now;
            if !self.in_place() {
                self.screens.clear();
                self.settle()?;
            }
        }
        if self.looked.is_none_or(|t| now.duration_since(t) >= LOOK) {
            self.looked = Some(now);
            let r: Vec<(RECT, RECT)> = self.screens.iter().map(|s| (s.all, s.work)).collect();
            self.view = veille::look(&r);
        }
        let v = &self.view;
        let stop = if self.hold {
            Some("vous l'avez mis en pause")
        } else if v.away {
            Some("économie d'énergie")
        } else if v.full {
            Some("un jeu ou une vidéo est en plein écran")
        } else if !v.hidden.is_empty() && v.hidden.iter().all(|h| *h) {
            Some("vos fenêtres le cachent")
        } else {
            None
        };
        // Un écran jamais dessiné l'est au moins une fois : sinon, l'ancien fond apparaîtrait en réduisant une fenêtre.
        let first = self.screens.iter().any(|s| !s.shown);
        if let Some(why) = stop.filter(|_| !first) {
            let since = *self.idle.get_or_insert(now);
            if let Some(Content::Video(p)) = &self.content {
                if since == now {
                    p.pause(true);
                }
                // Pendant un jeu, la mémoire compte aussi.
                if now.duration_since(since) > Duration::from_secs(20) {
                    self.content = Some(Content::Asleep(p.position()));
                }
            }
            self.say(Status::Paused(why));
            return Ok(LOOK);
        }
        if self.idle.take().is_some() {
            match &self.content {
                Some(Content::Video(p)) => p.pause(false),
                Some(Content::Asleep(at)) => {
                    let at = *at;
                    match self.open(self.gpu.as_ref().context("carte graphique")?, &what) {
                        Ok(c) => {
                            if let Content::Video(p) = &c {
                                p.seek(at);
                            }
                            self.content = Some(c);
                        }
                        Err(e) => return Ok(self.fail(e)),
                    }
                }
                _ => {}
            }
            self.fresh = true;
        }

        // Faire avancer ce qui est montré.
        let (moved, wait) = match self.advance(now, dt) {
            Ok(x) => x,
            Err(e) if self.gpu.as_ref().is_some_and(|g| g.is_alive()) => return Ok(self.fail(e)),
            Err(e) => return Err(e),
        };
        let fading = self.screens.iter().any(|s| s.fade < 1.0);
        if moved || self.fresh || fading || first {
            let mut mouse = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut mouse);
            }
            let mut painted = false;
            for i in 0..self.screens.len() {
                let hidden = self.view.hidden.get(i).copied().unwrap_or(false) || self.view.full;
                let s = &mut self.screens[i];
                if s.shown && (hidden || s.fixed && s.fade >= 1.0 && !self.fresh) {
                    continue;
                }
                let (w, h) = s.size();
                // La souris est suivie en douceur.
                let k = 1.0 - (-dt as f32 * 3.0).exp();
                for (m, to) in s.mouse.iter_mut().zip([(mouse.x - s.all.left) as f32 / w as f32, (mouse.y - s.all.top) as f32 / h as f32]) {
                    *m += (to.clamp(0.0, 1.0) - *m) * k;
                }
                if let Some(Content::Scene { most, .. }) = &self.content {
                    let small = (w.max(1) > *most).then(|| (*most, (h * *most / w).max(1))).or((s.fade < 1.0).then_some((w, h)));
                    if s.small.as_ref().map(|(l, _)| l.size) != small {
                        s.small = match (&self.gpu, small) {
                            (Some(g), Some((w, h))) => {
                                let l = g.layer(w, h, None)?;
                                let t = g.target(&l.texture)?;
                                Some((l, t))
                            }
                            _ => None,
                        };
                    }
                } else {
                    s.small = None;
                }
                let to = self.screens[i].target.clone();
                if !self.paint(i, &to)? {
                    continue;
                }
                painted = true;
                let s = &mut self.screens[i];
                unsafe {
                    s.chain.Present(0, DXGI_PRESENT(0)).ok()?;
                    if !std::mem::replace(&mut s.shown, true) {
                        let _ = ShowWindow(s.window, SW_SHOWNOACTIVATE);
                    }
                }
                if s.fade < 1.0 {
                    s.fade = (s.fade + dt as f32 / FADE).min(1.0);
                    if s.fade >= 1.0 {
                        s.old = None;
                    }
                }
            }
            if painted {
                self.fresh = false;
                self.counts.images.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if crate::ui::is_open() && self.reflected.elapsed() > Duration::from_millis(30) {
                    self.reflected = now;
                    self.reflect()?;
                }
                self.say(Status::Playing);
            }
        }
        Ok(if fading { wait.min(Duration::from_millis(16)) } else { wait })
    }

    /// Dessine le fond en petit, et le donne à la fenêtre de GlassDesk.
    fn reflect(&mut self) -> Result<()> {
        let (Some(g), Some(c), Some(s)) = (&self.gpu, &self.content, self.screens.first()) else { return Ok(()) };
        let (w, h) = s.size();
        let size = (SMALL, (SMALL * h / w.max(1)).max(1));
        if self.glass.as_ref().map(|(l, ..)| l.size) != Some(size) {
            let l = g.layer(size.0, size.1, None)?;
            let t = g.target(&l.texture)?;
            self.glass = Some((l, t, g.readable(size.0, size.1)?));
        }
        let Some((l, t, r)) = &self.glass else { return Ok(()) };
        match c {
            Content::Scene { program, .. } => g.draw_scene(program, t, Moment { size: [size.0 as f32, size.1 as f32], time: self.clock as f32, mouse: s.mouse, _a: 0.0, _b: [0.0; 2] }),
            Content::Picture { layer, .. } => g.draw_images(layer, None, 1.0, t, size),
            Content::Video(p) => match p.image() {
                Some(i) => g.draw_images(i, None, 1.0, t, size),
                None => return Ok(()),
            },
            _ => return Ok(()),
        }
        let b = g.read(l, r)?;
        let mut m = self.mirror.image.lock();
        let n = m.as_ref().map(|(n, ..)| n + 1).unwrap_or(1);
        *m = Some((n, [size.0 as usize, size.1 as usize], b));
        drop(m);
        crate::ui::wake();
        Ok(())
    }

    /// Ce fond ne peut pas être montré : on le dit, et on rend le bureau.
    fn fail(&mut self, e: anyhow::Error) -> Duration {
        crate::journal!("fond impossible : {e:#}");
        self.forget();
        self.what = None;
        self.say(Status::Failed(format!("{e:#}")));
        Duration::from_secs(3600)
    }

    /// Passe à l'image suivante. Renvoie si elle a changé, et quand regarder de nouveau.
    fn advance(&mut self, now: Instant, dt: f64) -> Result<(bool, Duration)> {
        let g = self.gpu.as_ref().context("carte graphique")?;
        let pace = if self.view.battery { Duration::from_micros(33_333) } else { Duration::from_micros(16_667) };
        let mut again = None;
        let mut ready = None;
        let r = match self.content.as_mut().context("rien à montrer")? {
            Content::Scene { .. } => {
                self.clock += dt;
                if self.clock > LONG {
                    self.clock = 20.0;
                }
                // Le temps de dessiner compte dans le rythme.
                (true, pace.saturating_sub(Duration::from_micros(1500)))
            }
            Content::Loading(r) => match r.try_recv() {
                Ok(l) => {
                    ready = Some(l?);
                    (false, Duration::ZERO)
                }
                Err(TryRecvError::Empty) => (false, Duration::from_millis(20)),
                Err(TryRecvError::Disconnected) => anyhow::bail!("l'image n'a pas pu être ouverte"),
            },
            Content::Picture { more: None, .. } => (false, LOOK),
            Content::Picture { layer, more: Some(m), due } => {
                if now < *due {
                    (false, *due - now)
                } else {
                    match m.try_recv() {
                        Ok(f) => {
                            g.update(layer, &f.pixels);
                            *due = (*due + f.lasts).max(now);
                            (true, *due - now)
                        }
                        Err(TryRecvError::Empty) => (false, Duration::from_millis(4)),
                        Err(TryRecvError::Disconnected) => (false, LOOK),
                    }
                }
            }
            Content::Video(p) => {
                if let Some(e) = p.error() {
                    anyhow::bail!(e);
                }
                match p.step(g)? {
                    Step::Same => (false, Duration::from_millis(5)),
                    Step::Frame => (true, Duration::from_millis(5)),
                    Step::Again(l) => {
                        again = Some(l);
                        (true, Duration::from_millis(5))
                    }
                }
            }
            Content::Asleep(_) => (false, LOOK),
        };
        if let Some(l) = ready {
            let layer = g.layer(l.size.0, l.size.1, Some(&l.first.pixels))?;
            self.content = Some(Content::Picture { layer, due: now + l.first.lasts.min(Duration::from_secs(3600)), more: l.more });
            self.fresh = true;
        }
        // La vidéo recommence : sa fin s'efface doucement sur son début.
        if let Some(l) = again {
            for s in &mut self.screens {
                s.old = Some(l.clone());
                s.fade = 0.0;
            }
        }
        Ok(r)
    }
}

/// Image d'un fichier pour la fenêtre de GlassDesk : celle du milieu d'une vidéo, ou l'image elle-même.
pub fn preview(file: &Path) -> Result<image::RgbImage> {
    let i = match fonds::picture(file) {
        Some(k) => {
            let mut r = image::ImageReader::open(file)?;
            r.set_format(k);
            r.decode().context("cette image est illisible")?.into_rgb8()
        }
        None => {
            let f = file.to_path_buf();
            std::thread::spawn(move || {
                super::init_thread()?;
                super::video::still(&f)
            })
            .join()
            .map_err(|_| anyhow::anyhow!("la vidéo n'a pas pu être ouverte"))??
        }
    };
    Ok(i)
}

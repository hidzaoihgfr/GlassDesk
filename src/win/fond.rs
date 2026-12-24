//! Le fond d'écran animé : une fenêtre par écran, posée derrière les icônes du bureau.
//!
//! Ces fenêtres vivent dans celle de l'explorateur : si leur fil traînait, tout le bureau gèlerait. Un fil ne fait donc que
//! les tenir, un autre dessine, et ce qui est long (ouvrir une image) se fait encore à côté.
use super::bureau::{self, Place};
use super::carte::{Gpu, Layer, Moment};
use super::veille::{self, View};
use super::video::{Player, Step};
use crate::app::Status;
use crate::fonds::{self, What};
use anyhow::{Context, Result};
use parking_lot::Mutex;
use std::collections::HashMap;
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

/// Réveille le fil qui dessine.
#[derive(Clone)]
struct Bell(Arc<Mutex<isize>>);
impl Bell {
    fn new() -> Bell {
        Bell(Arc::new(Mutex::new(unsafe { CreateEventW(None, false, false, None) }.map(|h| h.0 as isize).unwrap_or(0))))
    }
    fn handle(&self) -> HANDLE {
        HANDLE(*self.0.lock() as *mut _)
    }
    fn ring(&self) {
        unsafe {
            let _ = SetEvent(self.handle());
        }
    }
}

pub struct Engine {
    tell: Sender<Order>,
    bell: Bell,
    join: Mutex<Option<std::thread::JoinHandle<()>>>,
    pub status: Arc<Mutex<Status>>,
    #[cfg_attr(not(feature = "essai"), allow(dead_code))]
    pub counts: Arc<Counts>,
    pub mirror: Arc<Mirror>,
}

impl Engine {
    pub fn start() -> Engine {
        let (tell, orders) = channel();
        let bell = Bell::new();
        let (status, counts) = (Arc::new(Mutex::new(Status::Off)), Arc::new(Counts::default()));
        let mirror = Arc::new(Mirror::default());
        let (s, c, m) = (status.clone(), counts.clone(), mirror.clone());
        let b = bell.clone();
        let join = std::thread::spawn(move || run(orders, b, s, c, m));
        Engine { tell, bell, join: Mutex::new(Some(join)), status, counts, mirror }
    }
    pub fn order(&self, o: Order) {
        let _ = self.tell.send(o);
        self.bell.ring();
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
    /// Au premier fond, la fenêtre se révèle peu à peu : de 0 à 1.
    seen: f32,
    mouse: [f32; 2],
    /// Écran d'un autre PC (Écho) : l'image y reste fixe, sinon elle occuperait le réseau en permanence.
    fixed: bool,
    /// Une première image a été demandée, puis finie : la fenêtre peut alors se montrer.
    drawn: bool,
    shown: bool,
}
impl Screen {
    fn size(&self) -> (u32, u32) {
        ((self.all.right - self.all.left) as u32, (self.all.bottom - self.all.top) as u32)
    }
}
impl Drop for Screen {
    fn drop(&mut self) {
        close(self.window);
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
    // Le principal d'abord : c'est lui que montre l'écran miniature.
    v.sort_by_key(|m| !m.main);
    v
}

/// Demande à une fenêtre de se fermer : seul le fil qui la tient peut le faire.
const CLOSE: u32 = WM_APP + 1;
/// Une fenêtre est à créer.
const MAKE: u32 = WM_APP + 2;

unsafe extern "system" fn on_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_PAINT => {
            let _ = ValidateRect(Some(h), None);
            LRESULT(0)
        }
        CLOSE => {
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

fn close(h: HWND) {
    unsafe {
        let _ = PostMessageW(Some(h), CLOSE, WPARAM(0), LPARAM(0));
    }
}

fn window(place: Place, r: RECT) -> Result<HWND> {
    unsafe {
        let me = GetModuleHandleW(None)?;
        let c = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.into(), lpszClassName: w!("GlassDeskFond"), ..Default::default() };
        RegisterClassW(&c);
        let h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, w!("GlassDeskFond"), w!("GlassDesk"), WS_POPUP, 0, 0, 16, 16, None, None, Some(me.into()), None)?;
        if let Err(e) = bureau::settle(h, place, r) {
            let _ = DestroyWindow(h);
            return Err(e);
        }
        Ok(h)
    }
}

struct Wish {
    place: (isize, Option<isize>),
    r: RECT,
    answer: Sender<Result<isize>>,
}
/// Le fil qui tient les fenêtres du bureau. Il ne fait rien d'autre, donc il répond toujours à l'explorateur.
struct Host {
    ask: Sender<Wish>,
    thread: u32,
}
impl Host {
    fn start() -> Host {
        let (ask, asked) = channel::<Wish>();
        let (id, got) = channel();
        std::thread::spawn(move || unsafe {
            let mut m = MSG::default();
            // Crée la file de messages avant de donner son numéro.
            let _ = PeekMessageW(&mut m, None, WM_USER, WM_USER, PM_NOREMOVE);
            let _ = id.send(GetCurrentThreadId());
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                if m.hwnd.is_invalid() && m.message == MAKE {
                    while let Ok(w) = asked.try_recv() {
                        let place = Place { host: HWND(w.place.0 as *mut _), icons: w.place.1.map(|i| HWND(i as *mut _)) };
                        let _ = w.answer.send(window(place, w.r).map(|h| h.0 as isize));
                    }
                }
                DispatchMessageW(&m);
            }
        });
        Host { ask, thread: got.recv().unwrap_or(0) }
    }
    fn open(&self, place: Place, r: RECT) -> Result<HWND> {
        let (answer, got) = channel();
        self.ask.send(Wish { place: (place.host.0 as isize, place.icons.map(|i| i.0 as isize)), r, answer }).ok().context("fenêtres arrêtées")?;
        unsafe { PostThreadMessageW(self.thread, MAKE, WPARAM(0), LPARAM(0))? };
        Ok(HWND(got.recv_timeout(Duration::from_secs(5)).context("l'explorateur ne répond pas")?? as *mut _))
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        // En s'arrêtant, ce fil emporte ses fenêtres.
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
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
    /// Un fond est déjà en place : après un changement d'écran, il revient d'un coup.
    known: bool,
    /// Le fond de Windows est redemandé : celui-ci s'efface.
    leaving: bool,
    host: Host,
    /// Image demandée à la carte, pas encore finie. Jamais plus d'une à la fois.
    sent: Option<Instant>,
    /// Part des images finies trop tard, et taille de dessin choisie en conséquence.
    slow: f32,
    scale: f32,
    /// Images finies à temps d'affilée, dernier essai de retour à une meilleure qualité, et moment du prochain permis.
    calm: u32,
    raised: Instant,
    settled: Instant,
    /// Ce qui convenait à chaque scène déjà montrée.
    scales: HashMap<&'static str, f32>,
    /// Moment prévu pour la prochaine image d'une scène.
    due: Instant,
    status: Arc<Mutex<Status>>,
    counts: Arc<Counts>,
    mirror: Arc<Mirror>,
    /// Où l'image du miroir est dessinée, puis lue. La dernière date de ce moment.
    glass: Option<(Layer, ID3D11RenderTargetView, ID3D11Texture2D)>,
    reflected: Instant,
    copied: bool,
}

fn run(orders: Receiver<Order>, bell: Bell, status: Arc<Mutex<Status>>, counts: Arc<Counts>, mirror: Arc<Mirror>) {
    if let Err(e) = super::init_thread() {
        crate::journal!("fond : {e:#}");
    }
    let timer = unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL);
        CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0)).ok()
    };
    let now = Instant::now();
    let mut s = Show {
        gpu: None,
        what: None,
        everywhere: true,
        hold: false,
        place: None,
        screens: vec![],
        content: None,
        view: View::default(),
        looked: None,
        checked: now,
        clock: 20.0,
        last: now,
        idle: None,
        fresh: true,
        known: false,
        leaving: false,
        host: Host::start(),
        sent: None,
        slow: 0.0,
        scale: 1.0,
        calm: 0,
        raised: now.checked_sub(Duration::from_secs(60)).unwrap_or(now),
        settled: now,
        scales: HashMap::new(),
        due: now,
        status,
        counts,
        mirror,
        glass: None,
        reflected: now,
        copied: false,
    };
    let mut told = String::new();
    loop {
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
            let most = wait.as_millis().min(3_600_000) as u32 + 100;
            match timer {
                Some(t) => {
                    let _ = SetWaitableTimer(t, &-(wait.as_nanos() as i64 / 100).max(1), 0, None, None, false);
                    WaitForMultipleObjects(&[bell.handle(), t], false, most);
                }
                None => drop(WaitForSingleObject(bell.handle(), wait.as_millis() as u32)),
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
        (self.glass, self.sent, self.copied) = (None, None, false);
        self.gpu = None;
        *self.mirror.image.lock() = None;
    }

    fn show(&mut self, what: Option<What>) {
        if what.is_none() {
            self.leaving = self.what.is_some();
            self.say(Status::Off);
            return;
        }
        self.leaving = false;
        if what == self.what && self.content.is_some() {
            return;
        }
        // Garder l'image actuelle, pour passer doucement à la suivante.
        for i in 0..self.screens.len() {
            if let Ok(Some(l)) = self.snapshot(i) {
                self.screens[i].old = Some(l);
                self.screens[i].fade = 0.0;
            }
        }
        self.content = None;
        self.what = what;
        // Une scène jamais vue est peut-être plus légère : on lui donne sa chance.
        if let Some(What::Scene(s)) = &self.what {
            self.scale = self.scales.get(s.id).copied().unwrap_or((self.scale * 1.5).min(1.0));
        }
        self.slow = 0.0;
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
            let window = self.host.open(place, m.all)?;
            let (w, h) = ((m.all.right - m.all.left) as u32, (m.all.bottom - m.all.top) as u32);
            let made = || -> Result<(IDXGISwapChain1, ID3D11RenderTargetView)> {
                let chain = g.chain(window, w, h)?;
                let t = g.target(&unsafe { chain.GetBuffer::<ID3D11Texture2D>(0) }?)?;
                Ok((chain, t))
            };
            match made() {
                Ok((chain, target)) => v.push(Screen { window, all: m.all, work: m.work, chain, target, small: None, old: None, fade: 1.0, seen: if self.known { 1.0 } else { 0.0 }, mouse: [0.5, 0.5], fixed: m.fixed, drawn: false, shown: false }),
                Err(e) => {
                    close(window);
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
        // Temps écoulé depuis la dernière image dessinée.
        let dt = now.duration_since(self.last).as_secs_f64().min(0.25);
        if self.leaving {
            self.last = now;
            for s in &mut self.screens {
                s.seen -= dt as f32 / 0.5;
                bureau::reveal(s.window, s.seen);
            }
            if self.screens.iter().any(|s| s.shown && s.seen > 0.0) {
                return Ok(Duration::from_millis(16));
            }
            (self.leaving, self.known, self.what) = (false, false, None);
        }
        let Some(what) = self.what.clone() else {
            self.forget();
            if !matches!(&*self.status.lock(), Status::Failed(_)) {
                self.say(Status::Off);
            }
            return Ok(Duration::from_secs(3600));
        };
        // La carte n'a pas fini l'image précédente : on ne lui en demande pas d'autre.
        if let (Some(t), Some(g)) = (self.sent, &self.gpu) {
            let spent = t.elapsed();
            if !g.passed() {
                if spent > Duration::from_secs(6) {
                    self.forget();
                    anyhow::bail!("la carte graphique ne répond plus");
                }
                return Ok(Duration::from_millis(2));
            }
            self.sent = None;
            let soft = g.soft;
            // Trop lente pour cette scène : elle est dessinée plus petite, d'un coup si le retard est grand.
            self.slow += ((spent > Duration::from_millis(26)) as u8 as f32 - self.slow) * 0.06;
            if spent > Duration::from_millis(90) {
                self.lighten((0.030 / spent.as_secs_f32()).sqrt().clamp(0.25, 0.85));
            } else if self.slow > 0.6 && !soft {
                self.lighten(0.8);
            }
            // La carte était peut-être seulement occupée ailleurs : la qualité remonte quand tout va bien.
            self.calm = if spent > Duration::from_millis(26) { 0 } else { self.calm + 1 };
            if self.calm > 900 && self.scale < 1.0 && !soft && now >= self.settled {
                (self.scale, self.calm, self.raised) = ((self.scale * 1.2).min(1.0), 0, now);
            }
            for s in self.screens.iter_mut().filter(|s| s.drawn && !s.shown) {
                s.shown = true;
                bureau::reveal(s.window, s.seen);
            }
            if std::mem::take(&mut self.copied) {
                self.reflect()?;
            }
        }
        if self.gpu.is_none() {
            let g = Gpu::new()?;
            if g.soft {
                self.scale = self.scale.min(0.4);
            }
            self.gpu = Some(g);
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
        let first = self.screens.iter().any(|s| !s.drawn);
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
        let covered = |i: usize| self.view.full || self.view.hidden.get(i).copied().unwrap_or(false);
        // Un écran caché finira son fondu quand on le reverra.
        let fading = self.screens.iter().enumerate().any(|(i, s)| !covered(i) && (s.fade < 1.0 || s.seen < 1.0));
        // Une scène suit son propre rythme, même pendant un fondu.
        let steady = matches!(self.content, Some(Content::Scene { .. }));
        if moved || self.fresh || first || (fading && !steady) {
            let mut mouse = POINT::default();
            unsafe {
                let _ = GetCursorPos(&mut mouse);
            }
            let mut painted = false;
            for i in 0..self.screens.len() {
                let hidden = self.view.hidden.get(i).copied().unwrap_or(false) || self.view.full;
                let s = &mut self.screens[i];
                if s.drawn && (hidden || s.fixed && s.fade >= 1.0 && s.seen >= 1.0 && !self.fresh) {
                    continue;
                }
                let (w, h) = s.size();
                // La souris est suivie en douceur.
                let k = 1.0 - (-dt as f32 * 3.0).exp();
                for (m, to) in s.mouse.iter_mut().zip([(mouse.x - s.all.left) as f32 / w as f32, (mouse.y - s.all.top) as f32 / h as f32]) {
                    *m += (to.clamp(0.0, 1.0) - *m) * k;
                }
                if let Some(Content::Scene { most, .. }) = &self.content {
                    let to = ((w.min(*most) as f32 * self.scale) as u32).max(w.min(400));
                    let small = (w > to).then(|| (to, (h * to / w).max(1))).or((s.fade < 1.0).then_some((w, h)));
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
                unsafe { s.chain.Present(0, DXGI_PRESENT(0)).ok()? };
                s.drawn = true;
                if s.shown && s.seen < 1.0 {
                    s.seen = (s.seen + dt as f32 / FADE).min(1.0);
                    bureau::reveal(s.window, s.seen * s.seen * (3.0 - 2.0 * s.seen));
                }
                if s.fade < 1.0 {
                    s.fade = (s.fade + dt as f32 / FADE).min(1.0);
                    if s.fade >= 1.0 {
                        s.old = None;
                    }
                }
            }
            if painted {
                self.last = now;
                (self.fresh, self.known) = (false, true);
                self.counts.images.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if crate::ui::is_open() && self.reflected.elapsed() > Duration::from_millis(30) {
                    self.reflected = now;
                    self.copy()?;
                }
                if let Some(g) = &self.gpu {
                    g.mark();
                    self.sent = Some(Instant::now());
                }
                self.say(Status::Playing);
            }
        }
        // Peu après une image : voir si la carte l'a finie.
        Ok(if fading || self.sent.is_some() { wait.min(Duration::from_millis(15)) } else { wait })
    }

    /// Cette carte peine : la scène est dessinée plus petite.
    fn lighten(&mut self, by: f32) {
        if let Some(What::Scene(s)) = &self.what {
            if self.scale > 0.15 {
                self.scale *= by;
                self.slow = 0.0;
                // Remontée trop tôt : on n'insiste pas avant un moment.
                if self.raised.elapsed() < Duration::from_secs(10) {
                    self.settled = Instant::now() + Duration::from_secs(600);
                }
                self.scales.insert(s.id, self.scale);
                crate::journal!("{} : dessinée à {:.0} % pour rester fluide", s.name, self.scale * 100.0);
            }
        }
    }

    /// Dessine le fond en petit, pour la fenêtre de GlassDesk.
    fn copy(&mut self) -> Result<()> {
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
        unsafe { g.ctx.CopyResource(r, &l.texture) };
        self.copied = true;
        Ok(())
    }

    /// Donne cette petite image à la fenêtre, une fois finie.
    fn reflect(&mut self) -> Result<()> {
        let (Some(g), Some((l, _, r))) = (&self.gpu, &self.glass) else { return Ok(()) };
        let size = l.size;
        let b = g.read(r, size)?;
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
        (self.what, self.known, self.leaving) = (None, false, false);
        self.say(Status::Failed(format!("{e:#}")));
        Duration::from_secs(3600)
    }

    /// Passe à l'image suivante. Renvoie si elle a changé, et quand regarder de nouveau.
    fn advance(&mut self, now: Instant, dt: f64) -> Result<(bool, Duration)> {
        let g = self.gpu.as_ref().context("carte graphique")?;
        let pace = Duration::from_micros(if g.soft { 100_000 } else if self.view.battery { 33_333 } else { 16_667 });
        let mut again = None;
        let mut ready = None;
        let r = match self.content.as_mut().context("rien à montrer")? {
            Content::Scene { .. } => {
                if now + Duration::from_micros(700) < self.due {
                    return Ok((false, self.due - now));
                }
                // Un rythme régulier, sans rattraper un retard.
                self.due = (self.due + pace).max(now + pace / 2);
                self.clock += dt;
                if self.clock > LONG {
                    self.clock = 20.0;
                }
                (true, self.due - now)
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

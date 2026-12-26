//! Le fond d'écran animé : un fond par écran, le même ou un autre, derrière les icônes du bureau.
//!
//! Un seul fil dessine, et n'attend jamais : ni un fichier, ni la carte graphique.
use super::bureau::{self, Place};
use super::carte::{Gpu, Layer, Moment};
use super::ecrans::{self, Ecran};
use super::fenetres::{close, Host};
use super::images::{load, Frame, Loaded};
use super::veille::{self, View};
use super::video::{Player, Step};
use crate::app::Status;
use crate::fonds::{self, Plan, What};
use anyhow::{Context, Result};
use parking_lot::Mutex;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::{ID3D11PixelShader, ID3D11RenderTargetView, ID3D11Texture2D};
use windows::Win32::Graphics::Dxgi::{IDXGISwapChain1, DXGI_PRESENT};
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub enum Order {
    Show(Plan),
    /// Pause demandée à la main.
    Hold(bool),
    /// L'explorateur a redémarré, ou les écrans ont changé.
    Desk,
    Quit,
}

/// Copie en petit d'un fond : son numéro, sa taille, et ses points (rouge, vert, bleu, transparence).
pub type Small = (u64, [usize; 2], Vec<u8>);

/// Ce que le moteur fait savoir, écran par écran.
#[derive(Default)]
pub struct Board {
    pub status: Mutex<HashMap<String, Status>>,
    /// Ce que montre le bureau, pour la fenêtre de GlassDesk.
    pub images: Mutex<HashMap<String, Small>>,
    /// Images dessinées, pour les essais.
    #[cfg_attr(not(feature = "essai"), allow(dead_code))]
    pub drawn: Mutex<HashMap<String, u64>>,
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
    pub board: Arc<Board>,
}

impl Engine {
    pub fn start() -> Engine {
        let (tell, orders) = channel();
        let (bell, board) = (Bell::new(), Arc::new(Board::default()));
        let (b, k) = (bell.clone(), board.clone());
        let join = std::thread::spawn(move || run(orders, b, k));
        Engine { tell, bell, join: Mutex::new(Some(join)), board }
    }
    pub fn order(&self, o: Order) {
        let _ = self.tell.send(o);
        self.bell.ring();
    }
    /// Retire les fonds. Attend que ce soit fait, mais pas plus de trois secondes.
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

const LOOK: Duration = Duration::from_millis(400);
/// Durée du passage d'un fond à l'autre.
const FADE: f32 = 0.9;
/// Au-delà, le temps d'une scène repart du début : les nombres de la carte graphique perdraient en précision.
const LONG: f64 = 4.0 * 3600.0;
/// Une image finie après ce délai est en retard.
const LATE: Duration = Duration::from_millis(26);
/// Largeur des copies en petit.
const SMALL: u32 = 640;

// ---------------- Un fond ----------------

enum Content {
    Scene { program: ID3D11PixelShader, most: u32 },
    Loading(Receiver<Result<Loaded>>),
    Picture { layer: Layer, more: Option<Receiver<Frame>>, due: Instant },
    Video(Player),
    /// Vidéo refermée pendant un jeu, pour rendre sa mémoire. Elle reprendra ici.
    Asleep(f64),
}

/// Un fond en cours, montré sur un ou plusieurs écrans.
struct Play {
    what: What,
    content: Content,
    /// Il vient d'avancer : à redessiner.
    moved: bool,
    /// Plus personne ne le voit depuis ce moment.
    idle: Option<Instant>,
    clock: f64,
    last: Instant,
    due: Instant,
    /// Dernière image d'une vidéo qui recommence : elle s'efface sur le début.
    again: Option<Layer>,
    // Une scène suit la carte graphique : dessinée plus petite si elle peine, plus grande quand tout va bien.
    painted: bool,
    scale: f32,
    slow: f32,
    calm: u32,
    raised: Instant,
    settled: Instant,
}

impl Play {
    fn open(g: &Gpu, what: What, scale: f32) -> Result<Play> {
        let now = Instant::now();
        Ok(Play {
            content: Self::content(g, &what)?,
            what,
            moved: false,
            idle: None,
            clock: 20.0,
            last: now,
            due: now,
            again: None,
            painted: false,
            scale: if g.soft { scale.min(0.4) } else { scale },
            slow: 0.0,
            calm: 0,
            raised: now.checked_sub(Duration::from_secs(60)).unwrap_or(now),
            settled: now,
        })
    }

    fn content(g: &Gpu, what: &What) -> Result<Content> {
        Ok(match what {
            What::Scene(s) => Content::Scene { program: g.program(s.code)?, most: s.most },
            What::File(f) if fonds::picture(f).is_some() => Content::Loading(load(f.clone())),
            What::File(f) => Content::Video(Player::open(g, f)?),
        })
    }

    fn is_scene(&self) -> bool {
        matches!(self.content, Content::Scene { .. })
    }
    fn is_ready(&self) -> bool {
        match &self.content {
            Content::Video(p) => p.image().is_some(),
            Content::Loading(_) | Content::Asleep(_) => false,
            _ => true,
        }
    }

    /// Avance jusqu'à maintenant. `seen` : quelqu'un le regarde. Renvoie quand regarder de nouveau.
    fn step(&mut self, g: &Gpu, now: Instant, seen: bool, battery: bool) -> Result<Duration> {
        self.moved = false;
        if !seen {
            let since = *self.idle.get_or_insert(now);
            if let Content::Video(p) = &self.content {
                if since == now {
                    p.pause(true);
                }
                // Pendant un jeu, la mémoire compte aussi.
                if now.duration_since(since) > Duration::from_secs(20) {
                    self.content = Content::Asleep(p.position());
                }
            }
            return Ok(LOOK);
        }
        if self.idle.take().is_some() {
            match &self.content {
                Content::Video(p) => p.pause(false),
                Content::Asleep(at) => {
                    let at = *at;
                    self.content = Self::content(g, &self.what)?;
                    if let Content::Video(p) = &self.content {
                        p.seek(at);
                    }
                }
                _ => {}
            }
            self.moved = true;
        }
        let mut ready = None;
        let wait = match &mut self.content {
            Content::Scene { .. } => {
                if now + Duration::from_micros(700) < self.due {
                    self.due - now
                } else {
                    // Un rythme régulier, sans rattraper un retard.
                    let pace = Duration::from_micros(if g.soft { 100_000 } else if battery { 33_333 } else { 16_667 });
                    self.due = (self.due + pace).max(now + pace / 2);
                    self.clock += now.duration_since(std::mem::replace(&mut self.last, now)).as_secs_f64().min(0.25);
                    if self.clock > LONG {
                        self.clock = 20.0;
                    }
                    self.moved = true;
                    self.due - now
                }
            }
            Content::Loading(r) => match r.try_recv() {
                Ok(l) => {
                    ready = Some(l?);
                    Duration::ZERO
                }
                Err(TryRecvError::Empty) => Duration::from_millis(20),
                Err(TryRecvError::Disconnected) => anyhow::bail!("l'image n'a pas pu être ouverte"),
            },
            Content::Picture { more: None, .. } | Content::Asleep(_) => LOOK,
            Content::Picture { layer, more: Some(m), due } => {
                if now < *due {
                    *due - now
                } else {
                    match m.try_recv() {
                        Ok(f) => {
                            g.update(layer, &f.pixels);
                            *due = (*due + f.lasts).max(now);
                            self.moved = true;
                            *due - now
                        }
                        Err(TryRecvError::Empty) => Duration::from_millis(4),
                        Err(TryRecvError::Disconnected) => LOOK,
                    }
                }
            }
            Content::Video(p) => {
                if let Some(e) = p.error() {
                    anyhow::bail!(e);
                }
                match p.step(g)? {
                    Step::Same => {}
                    Step::Frame => self.moved = true,
                    Step::Again(l) => (self.moved, self.again) = (true, Some(l)),
                }
                Duration::from_millis(5)
            }
        };
        if let Some(l) = ready {
            let layer = g.layer(l.size.0, l.size.1, Some(&l.first.pixels))?;
            self.content = Content::Picture { layer, due: now + l.first.lasts.min(Duration::from_secs(3600)), more: l.more };
            self.moved = true;
        }
        Ok(wait)
    }

    /// Dessine à cette taille. `small` : où dessiner une scène trop lourde pour sa taille entière.
    fn draw(&self, g: &Gpu, to: &ID3D11RenderTargetView, size: (u32, u32), mouse: [f32; 2], small: Option<&(Layer, ID3D11RenderTargetView)>, old: Option<&Layer>, k: f32) {
        let old = old.filter(|_| k < 1.0);
        match &self.content {
            Content::Scene { program, .. } => {
                let m = |s: (u32, u32)| Moment { size: [s.0 as f32, s.1 as f32], time: self.clock as f32, mouse, _a: 0.0, _b: [0.0; 2] };
                match small {
                    Some((l, t)) => {
                        g.draw_scene(program, t, m(l.size));
                        g.draw_images(l, old, k, to, size);
                    }
                    None => g.draw_scene(program, to, m(size)),
                }
            }
            Content::Picture { layer, .. } => g.draw_images(layer, old, k, to, size),
            Content::Video(p) => {
                if let Some(l) = p.image() {
                    g.draw_images(l, old, k, to, size);
                }
            }
            Content::Loading(_) | Content::Asleep(_) => {}
        }
    }

    /// La carte a mis ce temps pour la dernière image : la qualité suit.
    fn judge(&mut self, spent: Duration, soft: bool) {
        let late = spent > LATE;
        self.slow += (late as u8 as f32 - self.slow) * 0.06;
        self.calm = if late { 0 } else { self.calm + 1 };
        let by = if spent > Duration::from_millis(90) {
            (0.030 / spent.as_secs_f32()).sqrt().clamp(0.25, 0.85)
        } else if self.slow > 0.6 && !soft {
            0.8
        } else {
            1.0
        };
        let now = Instant::now();
        if by < 1.0 && self.scale > 0.15 {
            (self.scale, self.slow) = (self.scale * by, 0.0);
            // Remontée trop tôt : on n'insiste pas avant un moment.
            if self.raised.elapsed() < Duration::from_secs(10) {
                self.settled = now + Duration::from_secs(600);
            }
        } else if self.calm > 900 && self.scale < 1.0 && !soft && now >= self.settled {
            // La carte était peut-être seulement occupée ailleurs.
            (self.scale, self.calm, self.raised) = ((self.scale * 1.2).min(1.0), 0, now);
        }
    }
}

// ---------------- Un écran ----------------

/// La fenêtre posée sur le bureau d'un écran.
struct Pane {
    window: HWND,
    chain: IDXGISwapChain1,
    target: ID3D11RenderTargetView,
    small: Option<(Layer, ID3D11RenderTargetView)>,
    /// Ce qui était montré juste avant, pour passer de l'un à l'autre en douceur.
    old: Option<Layer>,
    fade: f32,
    /// Au premier fond, la fenêtre se révèle peu à peu : de 0 à 1.
    seen: f32,
    mouse: [f32; 2],
    fresh: bool,
    /// Une première image a été demandée, puis finie : la fenêtre peut alors se montrer.
    drawn: bool,
    shown: bool,
    last: Instant,
    /// Copie en petit pour la fenêtre de GlassDesk : dessinée, puis lue une fois finie.
    glass: Option<(Layer, ID3D11RenderTargetView, ID3D11Texture2D)>,
    reflected: Instant,
    copied: bool,
}
impl Drop for Pane {
    fn drop(&mut self) {
        close(self.window);
    }
}

struct Screen {
    who: Ecran,
    /// Le fond qu'il doit montrer. `None` : celui de Windows.
    wish: Option<What>,
    pane: Option<Pane>,
    leaving: bool,
}
impl Screen {
    fn size(&self) -> (u32, u32) {
        ((self.who.all.right - self.who.all.left) as u32, (self.who.all.bottom - self.who.all.top) as u32)
    }
}

// ---------------- Le fil du fond ----------------

struct Show {
    gpu: Option<Gpu>,
    plan: Plan,
    hold: bool,
    place: Option<Place>,
    screens: Vec<Screen>,
    plays: Vec<Play>,
    view: View,
    looked: Option<Instant>,
    checked: Instant,
    host: Host,
    /// Images demandées à la carte, pas encore finies. Jamais plus d'une à la fois.
    sent: Option<Instant>,
    /// Ce qui convenait à chaque scène déjà montrée.
    scales: HashMap<&'static str, f32>,
    /// Écrans déjà habillés : après un changement, leur fond revient d'un coup.
    known: HashSet<String>,
    board: Arc<Board>,
}

fn run(orders: Receiver<Order>, bell: Bell, board: Arc<Board>) {
    if let Err(e) = super::init_thread() {
        crate::journal!("fond : {e:#}");
    }
    // Jamais en basse priorité : sur un PC à fond, il resterait en pause des secondes en tenant de la mémoire que le menu attend.
    let timer = unsafe {
        CreateWaitableTimerExW(None, None, CREATE_WAITABLE_TIMER_HIGH_RESOLUTION, TIMER_ALL_ACCESS.0).or_else(|_| CreateWaitableTimerExW(None, None, 0, TIMER_ALL_ACCESS.0)).ok()
    };
    let mut s = Show {
        gpu: None,
        plan: Plan::default(),
        hold: false,
        place: None,
        screens: vec![],
        plays: vec![],
        view: View::default(),
        looked: None,
        checked: Instant::now(),
        host: Host::start(),
        sent: None,
        scales: HashMap::new(),
        known: HashSet::new(),
        board,
    };
    let mut told = String::new();
    loop {
        loop {
            match orders.try_recv() {
                Ok(Order::Show(p)) => s.show(p),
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
    fn say(&self, key: &str, s: Status) {
        let mut all = self.board.status.lock();
        if all.get(key) != Some(&s) {
            all.insert(key.into(), s);
            drop(all);
            crate::ui::wake();
        }
    }

    /// Oublie tout ce qui vit sur la carte graphique.
    fn forget(&mut self) {
        self.plays.clear();
        self.screens.iter_mut().for_each(|s| s.pane = None);
        (self.gpu, self.sent) = (None, None);
        self.board.images.lock().clear();
    }

    fn play(&self, w: &Option<What>) -> Option<&Play> {
        w.as_ref().and_then(|w| self.plays.iter().find(|p| p.what == *w))
    }

    /// Nouveau choix : chaque écran passe doucement de l'ancien au nouveau.
    fn show(&mut self, plan: Plan) {
        self.plan = plan;
        self.looked = None;
        for i in 0..self.screens.len() {
            let new = self.plan.on(&self.screens[i].who.key, self.screens[i].who.main);
            if new == self.screens[i].wish && !self.screens[i].leaving {
                if new.is_none() {
                    let key = self.screens[i].who.key.clone();
                    self.say(&key, Status::Off);
                }
                continue;
            }
            let picture = self.snapshot(i).ok().flatten();
            let s = &mut self.screens[i];
            s.leaving = new.is_none() && s.pane.is_some();
            s.wish = new;
            if let Some(p) = s.pane.as_mut().filter(|_| !s.leaving) {
                p.fresh = true;
                if picture.is_some() {
                    (p.old, p.fade) = (picture, 0.0);
                }
            }
            let key = s.who.key.clone();
            if s.wish.is_none() {
                self.known.remove(&key);
                self.board.images.lock().remove(&key);
                self.say(&key, Status::Off);
            }
        }
    }

    /// Ce que montre un écran, gardé pour le fondu.
    fn snapshot(&self, i: usize) -> Result<Option<Layer>> {
        let s = &self.screens[i];
        let (Some(g), Some(p), Some(play)) = (&self.gpu, &s.pane, self.play(&s.wish)) else { return Ok(None) };
        if !p.shown || !play.is_ready() {
            return Ok(None);
        }
        let l = g.layer(s.size().0, s.size().1, None)?;
        play.draw(g, &g.target(&l.texture)?, s.size(), p.mouse, p.small.as_ref(), None, 1.0);
        Ok(Some(l))
    }

    /// Prépare une fenêtre sur chaque écran qui en a besoin.
    fn settle(&mut self) -> Result<()> {
        let g = self.gpu.as_ref().context("carte graphique")?;
        let place = bureau::place()?;
        let mut n = 0;
        for s in self.screens.iter_mut().filter(|s| s.wish.is_some() && s.pane.is_none()) {
            let window = self.host.open(place, s.who.all)?;
            let made = || -> Result<(IDXGISwapChain1, ID3D11RenderTargetView)> {
                let chain = g.chain(window, s.size().0, s.size().1)?;
                let t = g.target(&unsafe { chain.GetBuffer::<ID3D11Texture2D>(0) }?)?;
                Ok((chain, t))
            };
            let (chain, target) = made().inspect_err(|_| close(window))?;
            let now = Instant::now();
            let seen = if self.known.contains(&s.who.key) { 1.0 } else { 0.0 };
            s.pane = Some(Pane { window, chain, target, small: None, old: None, fade: 1.0, seen, mouse: [0.5, 0.5], fresh: true, drawn: false, shown: false, last: now, glass: None, reflected: now, copied: false });
            s.leaving = false;
            n += 1;
        }
        if n > 0 {
            crate::journal!("fond posé sur {n} écran(s), par {}", g.name);
        }
        self.place = Some(place);
        self.looked = None;
        Ok(())
    }

    /// Les fenêtres sont-elles toujours là, juste derrière les icônes ?
    fn in_place(&self) -> bool {
        let Some(place) = self.place else { return false };
        let ours: Vec<HWND> = self.screens.iter().filter_map(|s| s.pane.as_ref().map(|p| p.window)).collect();
        unsafe {
            ours.iter().all(|w| IsWindow(Some(*w)).as_bool())
                && match place.icons {
                    Some(i) => ours.is_empty() || GetWindow(i, GW_HWNDNEXT).is_ok_and(|n| ours.contains(&n)),
                    None => true,
                }
        }
    }

    /// Ce fond ne peut pas être montré : on le dit, et on rend ces écrans à Windows.
    fn fail(&mut self, what: &What, e: anyhow::Error) {
        crate::journal!("fond impossible : {e:#}");
        self.plays.retain(|p| p.what != *what);
        for i in 0..self.screens.len() {
            let s = &mut self.screens[i];
            if s.wish.as_ref() == Some(what) {
                (s.wish, s.leaving) = (None, s.pane.is_some());
                let key = s.who.key.clone();
                self.known.remove(&key);
                self.board.images.lock().remove(&key);
                self.say(&key, Status::Failed(format!("{e:#}")));
            }
        }
    }

    /// La carte a-t-elle fini l'image précédente ? Renvoie le temps à attendre si non.
    fn card(&mut self) -> Result<Option<Duration>> {
        let (Some(t), Some(g)) = (self.sent, &self.gpu) else { return Ok(None) };
        let spent = t.elapsed();
        if !g.passed() {
            if spent > Duration::from_secs(6) {
                self.forget();
                anyhow::bail!("la carte graphique ne répond plus");
            }
            return Ok(Some(Duration::from_millis(2)));
        }
        self.sent = None;
        for p in &mut self.plays {
            if !std::mem::take(&mut p.painted) {
                continue;
            }
            let before = p.scale;
            if p.is_scene() {
                p.judge(spent, g.soft);
            }
            if let (What::Scene(s), true) = (&p.what, p.scale != before) {
                self.scales.insert(s.id, p.scale);
                if p.scale < before {
                    crate::journal!("{} : dessinée à {:.0} % pour rester fluide", s.name, p.scale * 100.0);
                }
            }
        }
        for s in &mut self.screens {
            let Some(p) = &mut s.pane else { continue };
            if p.drawn && !p.shown {
                p.shown = true;
                bureau::reveal(p.window, p.seen);
            }
            if let (true, Some((l, _, r))) = (std::mem::take(&mut p.copied), &p.glass) {
                let b = g.read(r, l.size)?;
                let mut all = self.board.images.lock();
                let n = all.get(&s.who.key).map(|(n, ..)| n + 1).unwrap_or(1);
                all.insert(s.who.key.clone(), (n, [l.size.0 as usize, l.size.1 as usize], b));
                drop(all);
                crate::ui::wake();
            }
        }
        Ok(None)
    }

    /// Une étape. Renvoie le temps à attendre avant la suivante.
    fn tick(&mut self) -> Result<Duration> {
        if let Some(w) = self.card()? {
            return Ok(w);
        }
        let now = Instant::now();
        if self.screens.is_empty() {
            let plan = &self.plan;
            self.screens = ecrans::all().into_iter().map(|who| Screen { wish: plan.on(&who.key, who.main), who, pane: None, leaving: false }).collect();
            self.looked = None;
            // Un écran débranché n'a plus rien à dire.
            let here: HashSet<String> = self.screens.iter().map(|s| s.who.key.clone()).collect();
            self.board.status.lock().retain(|k, _| here.contains(k));
            self.board.images.lock().retain(|k, _| here.contains(k));
        }

        // Ceux qui redonnent le fond de Windows s'effacent.
        let mut wait = Duration::from_secs(3600);
        for s in self.screens.iter_mut().filter(|s| s.leaving) {
            let Some(p) = &mut s.pane else { continue };
            p.seen -= now.duration_since(std::mem::replace(&mut p.last, now)).as_secs_f32().min(0.1) / 0.5;
            bureau::reveal(p.window, p.seen);
            if p.shown && p.seen > 0.0 {
                wait = Duration::from_millis(15);
            } else {
                (s.pane, s.leaving) = (None, false);
            }
        }
        if self.screens.iter().all(|s| s.wish.is_none()) {
            if wait > LOOK {
                self.forget();
            }
            return Ok(wait);
        }
        if self.gpu.is_none() {
            self.gpu = Some(Gpu::new()?);
        }

        // Un fond choisi pour deux écrans n'est ouvert qu'une fois.
        let wishes: Vec<What> = self.screens.iter().filter_map(|s| s.wish.clone()).collect();
        self.plays.retain(|p| wishes.contains(&p.what));
        for w in wishes {
            if self.plays.iter().any(|p| p.what == w) {
                continue;
            }
            let scale = match &w {
                What::Scene(s) => self.scales.get(s.id).copied().unwrap_or(1.0),
                _ => 1.0,
            };
            match Play::open(self.gpu.as_ref().context("carte graphique")?, w.clone(), scale) {
                Ok(p) => self.plays.push(p),
                Err(e) => self.fail(&w, e),
            }
        }

        if now.duration_since(self.checked) > Duration::from_secs(2) {
            self.checked = now;
            if !self.in_place() {
                self.screens.iter_mut().for_each(|s| s.pane = None);
            }
        }
        if self.screens.iter().any(|s| s.wish.is_some() && s.pane.is_none()) {
            self.settle()?;
        }
        if self.looked.is_none_or(|t| now.duration_since(t) >= LOOK) {
            self.looked = Some(now);
            let r: Vec<(RECT, RECT)> = self.screens.iter().map(|s| (s.who.all, s.who.work)).collect();
            self.view = veille::look(&r);
        }
        let v = &self.view;
        let all = if self.hold {
            Some("vous l'avez mis en pause")
        } else if v.away {
            Some("économie d'énergie")
        } else if v.full {
            Some("un jeu ou une vidéo est en plein écran")
        } else {
            None
        };
        let why: Vec<Option<&'static str>> = (0..self.screens.len()).map(|i| all.or(v.hidden.get(i).copied().unwrap_or(false).then_some("vos fenêtres le cachent"))).collect();
        let battery = v.battery;

        // Faire avancer chaque fond, s'il est vu quelque part.
        let g = self.gpu.as_ref().context("carte graphique")?;
        let mut wrong = vec![];
        for p in &mut self.plays {
            let seen = self.screens.iter().zip(&why).any(|(s, w)| s.wish.as_ref() == Some(&p.what) && (w.is_none() || s.pane.as_ref().is_some_and(|p| !p.drawn)));
            match p.step(g, now, seen, battery) {
                Ok(d) => wait = wait.min(d),
                Err(e) if g.is_alive() => wrong.push((p.what.clone(), e)),
                Err(e) => return Err(e),
            }
            if let Some(l) = p.again.take() {
                for x in self.screens.iter_mut().filter(|s| s.wish.as_ref() == Some(&p.what)).filter_map(|s| s.pane.as_mut()) {
                    (x.old, x.fade) = (Some(l.clone()), 0.0);
                }
            }
        }
        for (w, e) in wrong {
            self.fail(&w, e);
            wait = Duration::ZERO;
        }

        let mut mouse = POINT::default();
        unsafe {
            let _ = GetCursorPos(&mut mouse);
        }
        let mut painted = false;
        for i in 0..self.screens.len() {
            let Some(at) = self.screens[i].wish.as_ref().and_then(|w| self.plays.iter().position(|p| p.what == *w)) else { continue };
            let key = self.screens[i].who.key.clone();
            if let Some(w) = why[i].filter(|_| self.screens[i].pane.as_ref().is_some_and(|p| p.drawn)) {
                self.say(&key, Status::Paused(w));
                continue;
            }
            if !self.plays[at].is_ready() {
                self.say(&key, Status::Loading);
                continue;
            }
            if self.paint(i, at, now, mouse)? {
                painted = true;
                *self.board.drawn.lock().entry(key.clone()).or_default() += 1;
                self.known.insert(key.clone());
            }
            self.say(&key, Status::Playing);
            if self.screens[i].pane.as_ref().is_some_and(|p| p.fade < 1.0 || p.seen < 1.0) {
                wait = wait.min(Duration::from_millis(15));
            }
        }
        if painted {
            if let Some(g) = &self.gpu {
                g.mark();
                self.sent = Some(Instant::now());
            }
        }
        // Peu après une image : voir si la carte l'a finie. Et toujours regarder si quelque chose cache les fonds.
        Ok(wait.min(if self.sent.is_some() { Duration::from_millis(15) } else { LOOK }))
    }

    /// Dessine un écran, si c'est utile. `true` : une image est partie.
    fn paint(&mut self, i: usize, at: usize, now: Instant, mouse: POINT) -> Result<bool> {
        let (Some(g), play) = (&self.gpu, &mut self.plays[at]) else { return Ok(false) };
        let s = &mut self.screens[i];
        let (w, h) = s.size();
        let (all, echo) = (s.who.all, s.who.echo);
        let Some(p) = &mut s.pane else { return Ok(false) };
        let fading = p.fade < 1.0 || (p.shown && p.seen < 1.0);
        // Une scène suit son propre rythme, même pendant un fondu.
        if !(play.moved || p.fresh || !p.drawn || (fading && !play.is_scene())) {
            return Ok(false);
        }
        let dt = now.duration_since(p.last);
        // L'écran d'Écho voyage par le réseau : trente images par seconde lui suffisent.
        if echo && p.drawn && !p.fresh && dt < Duration::from_millis(30) {
            return Ok(false);
        }
        p.last = now;
        let dt = dt.as_secs_f32().min(0.25);
        // La souris est suivie en douceur.
        let k = 1.0 - (-dt * 3.0).exp();
        for (m, to) in p.mouse.iter_mut().zip([(mouse.x - all.left) as f32 / w as f32, (mouse.y - all.top) as f32 / h as f32]) {
            *m += (to.clamp(0.0, 1.0) - *m) * k;
        }
        let small = match &play.content {
            Content::Scene { most, .. } => {
                let to = ((w.min(*most) as f32 * play.scale) as u32).max(w.min(400));
                (w > to).then(|| (to, (h * to / w).max(1))).or((p.fade < 1.0).then_some((w, h)))
            }
            _ => None,
        };
        if p.small.as_ref().map(|(l, _)| l.size) != small {
            p.small = match small {
                Some((w, h)) => {
                    let l = g.layer(w, h, None)?;
                    let t = g.target(&l.texture)?;
                    Some((l, t))
                }
                None => None,
            };
        }
        play.draw(g, &p.target, (w, h), p.mouse, p.small.as_ref(), p.old.as_ref(), p.fade * p.fade * (3.0 - 2.0 * p.fade));
        unsafe { p.chain.Present(0, DXGI_PRESENT(0)).ok()? };
        (p.drawn, p.fresh, play.painted) = (true, false, true);
        if p.shown && p.seen < 1.0 {
            p.seen = (p.seen + dt / FADE).min(1.0);
            bureau::reveal(p.window, p.seen * p.seen * (3.0 - 2.0 * p.seen));
        }
        if p.fade < 1.0 {
            p.fade = (p.fade + dt / FADE).min(1.0);
            if p.fade >= 1.0 {
                p.old = None;
            }
        }
        // La même chose en petit, pour la fenêtre de GlassDesk.
        if crate::ui::is_open() && now.duration_since(p.reflected) > Duration::from_millis(30) {
            p.reflected = now;
            let size = (SMALL, (SMALL * h / w.max(1)).max(1));
            if p.glass.as_ref().map(|(l, ..)| l.size) != Some(size) {
                let l = g.layer(size.0, size.1, None)?;
                let t = g.target(&l.texture)?;
                p.glass = Some((l, t, g.readable(size.0, size.1)?));
            }
            if let Some((l, t, r)) = &p.glass {
                play.draw(g, t, size, p.mouse, None, None, 1.0);
                unsafe { g.ctx.CopyResource(r, &l.texture) };
                p.copied = true;
            }
        }
        Ok(true)
    }
}

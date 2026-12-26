//! La musique en cours, quel que soit le lecteur : ce que Windows en sait, ses boutons et son volume.
//! Rien n'est enregistré, et rien ne sort de ce PC : seule la barre des tâches le reçoit.
use super::{barre, menu, text, wide};
use crate::app::Shared;
use crate::config::Look;
use crate::morceau::{cover, program, Ramp, Song};
use std::cell::RefCell;
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, Result, BOOL, PCWSTR, PWSTR};
use windows::Foundation::TypedEventHandler;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionMediaProperties as Properties, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{Buffer, DataReader, InputStreamOptions};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("GlassDeskMusique");
/// Quelque chose a changé, et quoi.
const LOOK: u32 = WM_APP + 1;
const STATE: usize = 0;
const TITLE: usize = 1;
/// Seulement l'avancée : certains lecteurs l'annoncent sans arrêt, cela peut attendre.
const PLACE: usize = 2;
/// Un lecteur s'est ouvert ou fermé.
const LIST: usize = 3;
/// Le menu Démarrer s'ouvre : ce qu'il va montrer doit être sûr.
const SURE: usize = 4;
const STOP: u32 = WM_APP + 2;
/// Un clic ou la molette sur la musique de la barre. Le même que dans `barre/src/musique.rs`.
const PLAYER: u32 = WM_APP + 5;
/// Les minuteries : regarder dans un instant, de temps en temps, faire glisser le volume, et vérifier un nouveau lecteur.
const SOON: usize = 1;
const OFTEN: usize = 2;
const SLIDE: usize = 3;
const AGAIN: usize = 4;
/// En pause depuis plus longtemps, la musique quitte la barre.
const PATIENCE: Duration = Duration::from_secs(600);
/// Un lecteur qui ne répond pas dans ce délai est figé.
const ENOUGH: Duration = Duration::from_secs(3);
/// Rien ne joue depuis aussi longtemps : la liste des lecteurs est peut-être périmée, on la redemande.
const RENEW: Duration = Duration::from_secs(10);
/// Un lecteur vient d'arriver : au bout de ce délai, on vérifie qu'il ne joue vraiment pas.
const DOUBT: Duration = Duration::from_secs(1);

/// La fenêtre de la musique, pour lui parler d'ailleurs.
static WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Le menu Démarrer s'ouvre : que joue-t-on en ce moment ?
pub fn wake() {
    post(WINDOW.load(Ordering::Relaxed), LOOK, SURE);
}
/// Un bouton du menu Démarrer. 1 : précédent, 2 : pause, 3 : suivant, 4 : ouvrir le lecteur.
pub fn press(what: usize) {
    post(WINDOW.load(Ordering::Relaxed), PLAYER, what);
}

/// Essais : ce que la dernière lecture a donné, puis l'étape en cours et depuis quand.
#[cfg(feature = "essai")]
pub static SAID: parking_lot::Mutex<(String, &str, Option<Instant>)> = parking_lot::Mutex::new((String::new(), "", None));
#[cfg(feature = "essai")]
pub static RENEWED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
#[cfg(feature = "essai")]
pub fn said() -> String {
    let s = SAID.lock();
    format!("{} listes neuves ; {} ; étape « {} » depuis {:.1?}", RENEWED.load(Ordering::Relaxed), s.0, s.1, s.2.map(|t| t.elapsed()).unwrap_or_default())
}
#[cfg(feature = "essai")]
fn step(what: &'static str) {
    let mut s = SAID.lock();
    (s.1, s.2) = (what, Some(Instant::now()));
}
#[cfg(not(feature = "essai"))]
fn step(_: &'static str) {}

/// Attend une réponse de Windows ou d'un lecteur, mais pas sans fin : un lecteur figé ne doit pas arrêter la musique pour toujours.
fn answer<T: Send + 'static>(ask: impl FnOnce(Box<dyn FnOnce(Result<T>) + Send>) -> Result<()>) -> Result<T> {
    let (tell, told) = channel();
    ask(Box::new(move |r| drop(tell.send(r))))?;
    told.recv_timeout(ENOUGH).unwrap_or_else(|_| Err(ERROR_TIMEOUT.to_hresult().into()))
}

/// Essais : tout ce que la molette a tourné.
#[cfg(feature = "essai")]
pub static TURNED: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

fn post(h: isize, msg: u32, w: usize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(h as *mut _)), msg, WPARAM(w), LPARAM(0));
    }
}

/// Suit la musique, et la montre dans la barre tant que les réglages le demandent.
pub struct Player {
    window: isize,
    gone: Receiver<()>,
}

impl Player {
    pub fn start(shared: Arc<Shared>) -> Player {
        let ((ok, made), (left, gone)) = (channel(), channel());
        std::thread::spawn(move || unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
            let me = open_window().map(|h| h.0 as isize).unwrap_or_default();
            WORKER.with(|w| *w.borrow_mut() = Some(Worker::new(me, shared)));
            WINDOW.store(me, Ordering::Relaxed);
            let _ = ok.send(me);
            if me != 0 {
                post(me, LOOK, STATE);
                let mut m = MSG::default();
                while GetMessageW(&mut m, None, 0, 0).as_bool() {
                    DispatchMessageW(&m);
                }
            }
            WINDOW.store(0, Ordering::Relaxed);
            drop(WORKER.with(|w| w.borrow_mut().take()));
            let _ = left.send(());
        });
        Player { window: made.recv().unwrap_or_default(), gone }
    }
    /// Les réglages ont changé.
    pub fn refresh(&self) {
        if self.window != 0 {
            post(self.window, LOOK, STATE);
        }
    }
}
impl Drop for Player {
    fn drop(&mut self) {
        if self.window != 0 {
            post(self.window, STOP, 0);
            // Un lecteur figé peut retenir ce fil : GlassDesk se ferme quand même.
            let _ = self.gone.recv_timeout(Duration::from_secs(1));
        }
    }
}

unsafe fn open_window() -> Result<HWND> {
    let me = GetModuleHandleW(None)?;
    let class = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.into(), lpszClassName: CLASS, ..Default::default() };
    RegisterClassW(&class);
    CreateWindowExW(WINDOW_EX_STYLE(0), CLASS, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(me.into()), None)
}

thread_local!(static WORKER: RefCell<Option<Worker>> = const { RefCell::new(None) });

unsafe extern "system" fn on_message(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let with = |f: &dyn Fn(&mut Worker)| {
        WORKER.with(|w| {
            if let Some(w) = w.try_borrow_mut().ok().as_mut().and_then(|w| w.as_mut()) {
                f(w);
            }
        });
        LRESULT(0)
    };
    match msg {
        // Un changement de morceau en annonce plusieurs d'affilée : une seule lecture suffit, un instant plus tard.
        LOOK => with(&|w| {
            match wp.0 {
                TITLE => w.picture_until = Some(Instant::now() + Duration::from_secs(8)),
                LIST => {
                    w.followed.clear();
                    // Une liste toute neuve peut s'annoncer elle-même : elle n'est vérifiée qu'une fois, et seulement s'il s'y trouve
                    // un lecteur. Il vient peut-être d'arriver, juste à ce moment-là.
                    let fresh = w.manager.as_ref().is_some_and(|m| m.3.elapsed() <= DOUBT);
                    let lonely = || w.manager.as_ref().is_none_or(|m| m.0.GetSessions().and_then(|s| s.Size()).unwrap_or(0) == 0);
                    if !fresh || !w.twice && !lonely() {
                        w.twice = fresh;
                        w.doubt = Some(Instant::now() + DOUBT);
                        SetTimer(Some(h), AGAIN, DOUBT.as_millis() as u32 + 50, None);
                    }
                }
                SURE => w.doubt = Some(Instant::now()),
                _ => {}
            }
            let wait = if wp.0 == PLACE { 500 } else { 70 };
            if w.soon.is_none_or(|s| s > wait) {
                w.soon = Some(wait);
                SetTimer(Some(h), SOON, wait, None);
            }
        }),
        WM_TIMER if wp.0 == SLIDE => with(&|w| {
            if w.gain.as_mut().is_none_or(|g| g.step()) {
                let _ = KillTimer(Some(h), SLIDE);
            }
        }),
        WM_TIMER => with(&|w| {
            if wp.0 != OFTEN {
                let _ = KillTimer(Some(h), wp.0);
            }
            if wp.0 == SOON {
                w.soon = None;
            }
            w.look();
        }),
        PLAYER => with(&|w| w.act(wp.0, lp.0)),
        STOP => {
            PostQuitMessage(0);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, msg, wp, lp),
    }
}

/// Un lecteur suivi : Windows prévient dès qu'il change de morceau, d'état ou de place dans le morceau.
struct Followed(Session, [i64; 3]);
impl Followed {
    fn new(s: Session, me: isize) -> Result<Followed> {
        let a = s.MediaPropertiesChanged(&TypedEventHandler::new(move |_, _| Ok(post(me, LOOK, TITLE))))?;
        let b = s.PlaybackInfoChanged(&TypedEventHandler::new(move |_, _| Ok(post(me, LOOK, STATE))))?;
        let c = s.TimelinePropertiesChanged(&TypedEventHandler::new(move |_, _| Ok(post(me, LOOK, PLACE))))?;
        Ok(Followed(s, [a, b, c]))
    }
}
impl Drop for Followed {
    fn drop(&mut self) {
        let _ = self.0.RemoveMediaPropertiesChanged(self.1[0]);
        let _ = self.0.RemovePlaybackInfoChanged(self.1[1]);
        let _ = self.0.RemoveTimelinePropertiesChanged(self.1[2]);
    }
}

fn name_of(s: &Session) -> String {
    s.SourceAppUserModelId().map(|i| i.to_string()).unwrap_or_default()
}
fn is_playing(s: &Session) -> bool {
    s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(Status::Playing)
}

struct Worker {
    me: isize,
    shared: Arc<Shared>,
    /// Lecture prévue dans ce temps-là, en millièmes de seconde.
    soon: Option<u32>,
    /// Lecture de temps en temps, au cas où Windows oublierait de prévenir.
    often: bool,
    /// La liste des lecteurs, telle que Windows l'a donnée, et quand.
    manager: Option<(Manager, i64, i64, Instant)>,
    /// À vérifier à partir de ce moment, si rien ne joue.
    doubt: Option<Instant>,
    /// La vérification prévue est déjà celle d'une liste toute neuve : la prochaine attendra.
    twice: bool,
    followed: Vec<Followed>,
    /// Le menu Démarrer montre aussi la musique, et ce qu'il en sait déjà.
    menu: bool,
    /// Les fenêtres de la barre à qui parler, et ce qu'elles savent déjà.
    doors: Vec<isize>,
    told: Option<(Song, Instant)>,
    picture: Option<Vec<u8>>,
    /// Celle que montre le menu.
    shown: Option<Vec<u8>>,
    /// La pochette arrive parfois après le titre : on la relit jusque-là.
    picture_until: Option<Instant>,
    /// Le lecteur écouté en dernier, et quand.
    heard: Option<(String, Instant)>,
    wheel: isize,
    gain: Option<Gain>,
}

impl Worker {
    fn new(me: isize, shared: Arc<Shared>) -> Worker {
        Worker { me, shared, soon: None, often: false, manager: None, doubt: None, twice: false, followed: vec![], menu: false, doors: vec![], told: None, picture: None, shown: None, picture_until: None, heard: None, wheel: 0, gain: None }
    }

    /// Ce que Windows dit des lecteurs se périme parfois. S'il relance le service qui tient leur liste, l'ancienne reste telle quelle :
    /// ses lecteurs ne répondent plus, et les nouveaux n'y entrent jamais. Et un lecteur qui se met à jouer à l'instant où l'on fait sa
    /// connaissance passe ensuite toujours pour arrêté. Une liste neuve remet tout en place.
    fn is_stale(&self, read: &Result<(Song, Option<Properties>)>) -> bool {
        #[cfg(feature = "essai")]
        if std::env::var_os("GLASSDESK_SANS_RELANCE").is_some() {
            return false;
        }
        let Some(age) = self.manager.as_ref().map(|m| m.3.elapsed()) else { return false };
        match read {
            Ok((s, _)) if s.playing => false,
            // Un lecteur figé n'y est pour rien : lui répond trop tard, pas à côté.
            Err(e) if e.code() == ERROR_TIMEOUT.to_hresult() => false,
            Err(_) if !self.followed.is_empty() => age > DOUBT,
            _ => age > RENEW || self.doubt.is_some_and(|t| Instant::now() >= t),
        }
    }
    fn drop_manager(&mut self) {
        self.followed.clear();
        if let Some((m, a, b, _)) = self.manager.take() {
            let _ = m.RemoveSessionsChanged(a);
            let _ = m.RemoveCurrentSessionChanged(b);
        }
    }
    fn leave(&mut self) {
        self.drop_manager();
        (self.told, self.picture) = (None, None);
        self.doors.clear();
        self.menu = false;
        menu::change(|s| s.song = None);
    }

    /// Regarde ce qui joue, et le dit à la barre et au menu si quelque chose a changé.
    fn look(&mut self) {
        let (on, menu) = {
            let c = self.shared.config.lock();
            (c.music && c.look == Look::Island, c.menu)
        };
        let h = HWND(self.me as *mut _);
        if on != self.often {
            self.often = on;
            unsafe {
                if on {
                    SetTimer(Some(h), OFTEN, 2000, None);
                } else {
                    let _ = KillTimer(Some(h), OFTEN);
                }
            }
        }
        // Le volume qu'on vient de régler reste sous la main un instant, puis on le relit : il a pu changer ailleurs.
        if self.gain.as_ref().is_some_and(|g| g.last.elapsed() > Duration::from_secs(2)) {
            self.gain = None;
        }
        if !on && !menu {
            return self.leave();
        }
        let doors = if on { barre::rooms() } else { vec![] };
        if doors != self.doors || menu != self.menu {
            // Une barre toute neuve ne sait encore rien.
            (self.doors, self.menu) = (doors, menu);
            (self.told, self.picture) = (None, None);
        }
        if self.doors.is_empty() && !menu {
            return;
        }
        let mut read = self.read();
        if self.is_stale(&read) {
            self.drop_manager();
            self.doubt = None;
            read = self.read();
            #[cfg(feature = "essai")]
            RENEWED.fetch_add(1, Ordering::Relaxed);
        }
        #[cfg(feature = "essai")]
        {
            static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
            let sessions = self.manager.as_ref().map(|m| m.0.GetSessions().map(|s| s.Size()));
            SAID.lock().0 = format!("lecture {} : {:?}, lecteurs {sessions:?}, suivis {}", N.fetch_add(1, Ordering::Relaxed), read.as_ref().map(|r| (&r.0.title, r.0.playing, r.0.shown)).map_err(|e| e.to_string()), self.followed.len());
        }
        let (song, properties) = read.unwrap_or_default();
        let other = self.told.as_ref().is_none_or(|(o, _)| (&o.player, &o.title, &o.artist) != (&song.player, &song.title, &song.artist));
        if other {
            self.picture_until = Some(Instant::now() + Duration::from_secs(8));
        }
        // La pochette d'abord : le nouveau titre apparaît avec la sienne.
        if song.shown && self.picture_until.is_some_and(|t| Instant::now() < t) {
            step("la pochette");
            let new = properties.and_then(picture_of).unwrap_or_default();
            if self.picture.as_ref() != Some(&new) && self.send(2, &new) {
                self.picture = Some(new);
            }
        }
        step("dire au menu et à la barre");
        if self.menu && self.told.as_ref().is_none_or(|(o, _)| (&o.title, &o.artist, o.playing, o.can, o.shown) != (&song.title, &song.artist, song.playing, song.can, song.shown)) || self.shown != self.picture {
            self.shown = self.picture.clone();
            let art = self.picture.as_deref().and_then(art);
            let s = song.shown.then(|| crate::menu::Song { title: song.title.clone(), artist: song.artist.clone(), playing: song.playing, can: [song.can[0], song.can[1], song.can[2]], cover: art });
            menu::change(|b| b.song = s);
        }
        if self.told.as_ref().is_none_or(|(o, t)| song.differs(o, t.elapsed().as_millis() as i64)) {
            self.told = self.send(1, song.text().as_bytes()).then(|| (song, Instant::now()));
        }
        step("attendre");
    }

    /// `false` : une des barres, trop occupée, n'a pas répondu.
    fn send(&self, what: usize, b: &[u8]) -> bool {
        // Windows ne transmet pas un envoi vide : un seul octet veut dire « sans pochette ».
        let b = if b.is_empty() { &[0] } else { b };
        let c = COPYDATASTRUCT { dwData: what, cbData: b.len() as u32, lpData: b.as_ptr() as *mut c_void };
        self.doors.iter().fold(true, |all, h| {
            let mut r = 0usize;
            unsafe { SendMessageTimeoutW(HWND(*h as *mut _), WM_COPYDATA, WPARAM(self.me as usize), LPARAM(&c as *const _ as isize), SMTO_ABORTIFHUNG, 1000, Some(&mut r)) };
            r == 1 && all
        })
    }

    fn manager(&mut self) -> Result<Manager> {
        if let Some((m, ..)) = &self.manager {
            return Ok(m.clone());
        }
        step("la liste");
        let (m, me) = (answer(|f| Manager::RequestAsync()?.when(f))?, self.me);
        let a = m.SessionsChanged(&TypedEventHandler::new(move |_, _| Ok(post(me, LOOK, LIST))))?;
        let b = m.CurrentSessionChanged(&TypedEventHandler::new(move |_, _| Ok(post(me, LOOK, TITLE))))?;
        self.manager = Some((m.clone(), a, b, Instant::now()));
        Ok(m)
    }

    /// Le lecteur à montrer : celui qui joue, sinon le dernier écouté.
    fn pick(&mut self) -> Result<Session> {
        let m = self.manager()?;
        let all: Vec<Session> = m.GetSessions()?.into_iter().collect();
        if all.len() != self.followed.len() || all.iter().zip(&self.followed).any(|(a, b)| name_of(a) != name_of(&b.0)) {
            self.followed = all.into_iter().filter_map(|s| Followed::new(s, self.me).ok()).collect();
        }
        let current = m.GetCurrentSession();
        if let Some(c) = current.as_ref().ok().filter(|c| is_playing(c)) {
            return Ok(c.clone());
        }
        let last = self.heard.as_ref().map(|h| h.0.as_str()).unwrap_or_default();
        let all = || self.followed.iter().map(|f| &f.0);
        all().find(|s| is_playing(s)).or_else(|| all().find(|s| name_of(s) == last)).cloned().map_or(current, Ok)
    }

    fn read(&mut self) -> Result<(Song, Option<Properties>)> {
        let s = self.pick()?;
        step("le morceau");
        let (player, p, info, t) = (name_of(&s), answer(|f| s.TryGetMediaPropertiesAsync()?.when(f))?, s.GetPlaybackInfo()?, s.GetTimelineProperties()?);
        let (playing, c) = (info.PlaybackStatus()? == Status::Playing, info.Controls()?);
        if playing {
            self.heard = Some((player.clone(), Instant::now()));
        }
        let ms = |t: windows::Foundation::TimeSpan| t.Duration / 10_000;
        let (start, end) = (ms(t.StartTime()?), ms(t.EndTime()?));
        let mut at = ms(t.Position()?) - start;
        if playing {
            // Windows donne la place dans le morceau à un moment passé : elle a avancé depuis.
            let now = unsafe { GetSystemTimeAsFileTime() };
            let now = ((now.dwHighDateTime as i64) << 32) | now.dwLowDateTime as i64;
            let past = (now - t.LastUpdatedTime()?.UniversalTime) / 10_000;
            at += if (0..end - start).contains(&past) { past } else { 0 };
        }
        let title = p.Title().map(|t| t.to_string()).unwrap_or_default();
        let heard = self.heard.as_ref().is_some_and(|(who, when)| *who == player && when.elapsed() < PATIENCE);
        let toggle = c.IsPlayPauseToggleEnabled().unwrap_or(false) || if playing { c.IsPauseEnabled() } else { c.IsPlayEnabled() }.unwrap_or(false);
        let can = [c.IsPreviousEnabled().unwrap_or(false), toggle, c.IsNextEnabled().unwrap_or(false), c.IsPlaybackPositionEnabled().unwrap_or(false)];
        let artist = p.Artist().map(|a| a.to_string()).unwrap_or_default();
        let shown = heard && !title.trim().is_empty();
        Ok((Song { player, title, artist, shown, playing, can, at: at.clamp(0, (end - start).max(0)), long: (end - start).max(0) }, Some(p)))
    }

    /// Un geste sur la barre. 1 : précédent, 2 : pause, 3 : suivant, 4 : ouvrir, 5 : molette, 6 : avancer jusque-là.
    fn act(&mut self, what: usize, value: isize) {
        let Ok(s) = self.pick() else { return };
        let _ = match what {
            1 => s.TrySkipPreviousAsync().map(drop),
            2 if s.GetPlaybackInfo().and_then(|i| i.Controls()?.IsPlayPauseToggleEnabled()).unwrap_or(false) => s.TryTogglePlayPauseAsync().map(drop),
            2 if is_playing(&s) => s.TryPauseAsync().map(drop),
            2 => s.TryPlayAsync().map(drop),
            3 => s.TrySkipNextAsync().map(drop),
            4 => return open(&name_of(&s), &self.told.as_ref().map(|t| t.0.title.clone()).unwrap_or_default()),
            5 => {
                // Un cran de molette vaut 120, et change le volume de 5 % ; un pavé tactile envoie de plus petits morceaux.
                #[cfg(feature = "essai")]
                TURNED.fetch_add(value as i32, std::sync::atomic::Ordering::Relaxed);
                self.wheel += value;
                let by = self.wheel / 24;
                self.wheel %= 24;
                if by == 0 {
                    return;
                }
                if self.gain.is_none() {
                    self.gain = Gain::open(&program(&name_of(&s)));
                }
                if let Some(g) = &mut self.gain {
                    barre::show_volume(g.turn(by as f32 / 100.0));
                    unsafe { SetTimer(Some(HWND(self.me as *mut _)), SLIDE, 15, None) };
                }
                return;
            }
            6 => s.TryChangePlaybackPositionAsync(value as i64 * 10_000).map(drop),
            _ => return,
        };
        // La barre a déjà changé son dessin : elle doit savoir ce que le lecteur a vraiment fait.
        self.told = None;
        let me = self.me;
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(900));
            post(me, LOOK, STATE);
        });
    }
}

/// La même pochette, pour le menu.
fn art(b: &[u8]) -> Option<Arc<eframe::egui::ColorImage>> {
    use eframe::egui::{Color32, ColorImage};
    let side = crate::morceau::SIDE as usize;
    (b.len() == side * side * 4).then(|| Arc::new(ColorImage::new([side, side], b.chunks_exact(4).map(|p| Color32::from_rgba_premultiplied(p[2], p[1], p[0], p[3])).collect())))
}

/// La pochette du morceau, prête à être montrée.
/// Lue à part, et attendue elle aussi un moment seulement.
fn picture_of(p: Properties) -> Option<Vec<u8>> {
    let (tell, told) = channel();
    std::thread::spawn(move || {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        drop(tell.send(picture(&p).ok()));
    });
    told.recv_timeout(ENOUGH).ok().flatten()
}
fn picture(p: &Properties) -> anyhow::Result<Vec<u8>> {
    let from = p.Thumbnail()?.OpenReadAsync()?.join()?;
    let size = from.Size()?;
    anyhow::ensure!((1..=8 << 20).contains(&size), "pochette de {size} octets");
    let b = Buffer::Create(size as u32)?;
    let b = from.ReadAsync(&b, size as u32, InputStreamOptions::None)?.join()?;
    let mut v = vec![0u8; b.Length()? as usize];
    DataReader::FromBuffer(&b)?.ReadBytes(&mut v)?;
    Ok(cover(image::load_from_memory(&v)?.into_rgba8()))
}

// ---------------- Le volume, et la fenêtre du lecteur ----------------

/// Le fichier d'un programme en cours.
pub fn file_of(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        ok.then(|| text(&b[..n as usize]))
    }
}
fn is_program(pid: u32, name: &str) -> bool {
    file_of(pid).and_then(|f| f.to_lowercase().rsplit('\\').next().map(|f| f.contains(name))).unwrap_or(false)
}

/// Le volume d'un programme, ou celui du PC s'il n'a pas le sien, en train d'aller vers celui demandé.
struct Gain {
    mine: Vec<ISimpleAudioVolume>,
    all: IAudioEndpointVolume,
    ramp: Ramp,
    last: Instant,
}

impl Gain {
    fn open(name: &str) -> Option<Gain> {
        unsafe {
            let list: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
            let device = list.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
            let all: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
            let mut mine: Vec<ISimpleAudioVolume> = vec![];
            if let Ok(list) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).and_then(|m| m.GetSessionEnumerator()) {
                for i in 0..list.GetCount().unwrap_or(0) {
                    let Ok(s) = list.GetSession(i).and_then(|s| s.cast::<IAudioSessionControl2>()) else { continue };
                    if !name.is_empty() && s.GetProcessId().is_ok_and(|pid| pid != 0 && is_program(pid, name)) {
                        mine.extend(s.cast());
                    }
                }
            }
            let now = mine.first().map_or_else(|| all.GetMasterVolumeLevelScalar(), |m| m.GetMasterVolume()).ok()?;
            Some(Gain { mine, all, ramp: Ramp::new(now), last: Instant::now() })
        }
    }
    /// Un peu plus ou un peu moins fort. Renvoie le volume visé, de 0 à 100.
    fn turn(&mut self, by: f32) -> usize {
        self.last = Instant::now();
        if by > 0.0 {
            for m in &self.mine {
                let _ = unsafe { m.SetMute(false, std::ptr::null()) };
            }
        }
        self.ramp.turn(by)
    }
    /// Un petit pas vers lui. `true` : arrivé.
    fn step(&mut self) -> bool {
        let done = self.ramp.step();
        unsafe {
            for m in &self.mine {
                let _ = m.SetMasterVolume(self.ramp.now, std::ptr::null());
            }
            if self.mine.is_empty() {
                let _ = self.all.SetMasterVolumeLevelScalar(self.ramp.now, std::ptr::null());
            }
        }
        done
    }
}

/// Les fenêtres ordinaires de ce programme, de la plus proche à la plus lointaine, avec leur titre.
fn windows_of(name: &str) -> Vec<(HWND, String)> {
    unsafe extern "system" fn one(h: HWND, to: LPARAM) -> BOOL {
        let mut hidden = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as *mut c_void, 4);
        let tool = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 != 0;
        if IsWindowVisible(h).as_bool() && hidden == 0 && !tool && GetWindow(h, GW_OWNER).is_err() {
            (*(to.0 as *mut Vec<HWND>)).push(h);
        }
        true.into()
    }
    let mut all: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(one), LPARAM(&mut all as *mut _ as isize));
        all.into_iter().filter_map(|h| {
            let (mut pid, mut t) = (0, [0u16; 512]);
            GetWindowThreadProcessId(h, Some(&mut pid));
            let n = GetWindowTextW(h, &mut t).max(0) as usize;
            (n > 0 && is_program(pid, name)).then(|| (h, text(&t[..n])))
        }).collect()
    }
}

/// Amène le lecteur devant.
fn open(player: &str, title: &str) {
    let name = program(player);
    if name.is_empty() {
        return;
    }
    let all = windows_of(&name);
    // Un navigateur a souvent plusieurs fenêtres : celle qui porte le titre du morceau, si possible.
    if let Some((h, _)) = all.iter().find(|(_, t)| !title.is_empty() && t.contains(title)).or(all.first()) {
        unsafe {
            if IsIconic(*h).as_bool() {
                let _ = ShowWindow(*h, SW_RESTORE);
            }
            let _ = SetForegroundWindow(*h);
            #[cfg(feature = "essai")]
            println!("        lecteur devant du premier coup : {}", GetForegroundWindow() == *h);
            // Windows refuse parfois à un programme resté derrière.
            if GetForegroundWindow() != *h {
                barre::bring(*h);
            }
        }
        return;
    }
    // Rangé près de l'horloge : le relancer le montre. Une application du Store s'ouvre par son nom.
    let store = player.contains('!') && player.chars().all(|c| c.is_ascii_alphanumeric() || "._-!".contains(c));
    let what = if store { Some(format!("shell:AppsFolder\\{player}")) } else { running(&name) };
    if let Some(f) = what.map(|f| wide(&f)) {
        unsafe { ShellExecuteW(None, w!("open"), PCWSTR(f.as_ptr()), None, None, SW_SHOWNORMAL) };
    }
}

/// Le fichier d'un programme qui tourne, retrouvé par son nom.
fn running(name: &str) -> Option<String> {
    use windows::Win32::System::Diagnostics::ToolHelp::*;
    unsafe {
        let s = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).ok()?;
        let mut e = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut found = None;
        let mut more = Process32FirstW(s, &mut e).is_ok();
        while more && found.is_none() {
            if text(&e.szExeFile).to_lowercase() == format!("{name}.exe") {
                found = file_of(e.th32ProcessID);
            }
            more = Process32NextW(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
        found
    }
}

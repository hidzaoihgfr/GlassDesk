//! Windows s'arrête net si on regarde ses morceaux pendant qu'une fenêtre de dossier se ferme. L'un attend donc toujours l'autre : une
//! fenêtre qu'on ferme pendant un regard se ferme juste après, et aucun regard ne commence tant qu'une fenêtre finit de partir. Il ne
//! supporte pas non plus qu'on cesse d'écouter pendant qu'il annonce un morceau : pour cela, toutes les fenêtres s'arrêtent ensemble, le
//! temps d'un clin d'œil.
use crate::fenetres;
use crate::liens::*;
use crate::winui::DispatcherQueue;
use std::sync::{Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

/// Un fil qui dessine, ou a dessiné, une fenêtre de dossier.
struct Thread {
    id: u32,
    handle: isize,
    /// Depuis quand sa fenêtre n'est plus là, ou pas encore en main.
    alone: Option<Instant>,
}
struct Gate {
    looking: Option<Instant>,
    /// Les fenêtres à qui on a demandé de se fermer.
    leaving: Vec<(isize, Instant)>,
    threads: Vec<Thread>,
    /// Les fenêtres pas encore en main, et depuis quand.
    young: Vec<(isize, Instant)>,
}
static GATE: Mutex<Gate> = Mutex::new(Gate { looking: None, leaving: vec![], threads: vec![], young: vec![] });
static FREE: Condvar = Condvar::new();
/// Jamais plus : une fenêtre doit toujours finir par se fermer, même si Windows ne répond pas.
const MOST: Duration = Duration::from_secs(2);

fn gate() -> MutexGuard<'static, Gate> {
    GATE.lock().unwrap_or_else(|e| e.into_inner())
}
impl Gate {
    /// Une fenêtre est-elle en train de s'ouvrir ? Certaines ne passent jamais en verre, comme le Panneau de configuration : elles ne
    /// comptent plus ensuite.
    fn is_opening(&mut self) -> bool {
        let new: Vec<isize> = fenetres::open().iter().filter(|o| !o.held).map(|o| o.window).collect();
        self.young.retain(|y| new.contains(&y.0));
        for w in new {
            if !self.young.iter().any(|y| y.0 == w) {
                self.young.push((w, Instant::now()));
            }
        }
        self.young.iter().any(|y| y.1.elapsed() < Duration::from_secs(3))
    }
    fn meet(&mut self, id: u32) {
        if id != 0 && !self.threads.iter().any(|t| t.id == id) {
            if let Ok(h) = unsafe { OpenThread(THREAD_SYNCHRONIZE, false, id) } {
                self.threads.push(Thread { id, handle: h.0 as isize, alone: None });
            }
        }
    }
}
/// Ce morceau appartient à une fenêtre de dossier : son fil est à surveiller.
pub fn meet(h: HWND) {
    let id = unsafe { GetWindowThreadProcessId(h, None) };
    gate().meet(id);
}

#[derive(PartialEq)]
pub enum Start {
    Go,
    /// Un regard est déjà en cours.
    Already,
    /// Une fenêtre finit de se fermer : à redemander un peu plus tard.
    Later,
}
/// Essai : 3, regarder sans arrêt ; 0, comme chez les gens.
pub fn variant() -> u32 {
    static V: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *V.get_or_init(|| std::fs::read_to_string("C:\\Users\\Public\\variante.txt").ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0))
}
pub static LOOKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub fn begin() -> Start {
    let mut g = gate();
    // Au-delà, plus personne ne viendra dire qu'il est fini.
    if g.looking.is_some_and(|t| t.elapsed() < Duration::from_secs(20)) {
        return Start::Already;
    }
    if g.is_opening() {
        return Start::Later;
    }
    let now = Instant::now();
    let open = fenetres::open();
    open.iter().for_each(|o| g.meet(o.thread));
    // Encore là bien après qu'on lui a demandé de se fermer ? Elle a refusé, et reste.
    g.leaving.retain(|(h, since)| unsafe { IsWindow(Some(HWND(*h as *mut _))) }.as_bool() && since.elapsed() < Duration::from_secs(4));
    g.threads.retain(|t| {
        let h = HANDLE(t.handle as *mut _);
        let over = unsafe { WaitForSingleObject(h, 0) } == WAIT_OBJECT_0;
        if over {
            let _ = unsafe { CloseHandle(h) };
        }
        !over
    });
    let Gate { leaving, threads, .. } = &mut *g;
    let mut busy = false;
    for t in threads {
        let there = open.iter().find(|o| o.thread == t.id && !leaving.iter().any(|l| l.0 == o.window));
        if there.is_some_and(|o| o.held) {
            t.alone = None;
            continue;
        }
        // Un fil peut aussi servir à autre chose ensuite : on n'attend pas sans fin.
        busy |= there.is_none() && t.alone.get_or_insert(now).elapsed() < Duration::from_secs(15);
    }
    if busy {
        return Start::Later;
    }
    g.looking = Some(now);
    Start::Go
}
pub fn end() {
    let t = gate().looking.take();
    FREE.notify_all();
    #[cfg(feature = "essai")]
    {
        let n = LOOKS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        let long = t.map(|t| t.elapsed()).unwrap_or_default();
        if long.as_millis() > 400 || n % 100 == 0 || variant() == 0 {
            crate::say(&format!("regard {n} de {} : {} ms", std::process::id(), long.as_millis()));
        }
    }
    let _ = t;
}

/// Le rendez-vous : toutes les fenêtres s'arrêtent, l'une d'elles fait ce qu'il y a à faire, et elles repartent.
struct Meeting {
    turn: usize,
    leader: isize,
    want: usize,
    here: usize,
    state: State,
}
#[derive(Clone, Copy, PartialEq)]
enum State {
    Coming,
    Working,
    Done,
    Missed,
}
static MEETING: Mutex<Meeting> = Mutex::new(Meeting { turn: 0, leader: 0, want: 0, here: 0, state: State::Missed });
static MOVED: Condvar = Condvar::new();
fn meeting() -> MutexGuard<'static, Meeting> {
    MEETING.lock().unwrap_or_else(|e| e.into_inner())
}
/// Sur le fil de cette fenêtre, qui ne fait rien d'autre tant que ce n'est pas fini.
pub fn come(h: HWND, turn: usize, work: impl FnOnce()) {
    let mut m = meeting();
    if m.turn != turn || m.state != State::Coming {
        return;
    }
    m.here += 1;
    MOVED.notify_all();
    if m.leader != h.0 as isize {
        drop(MOVED.wait_timeout_while(m, MOST, |m| m.turn == turn && matches!(m.state, State::Coming | State::Working)));
        return;
    }
    m = MOVED.wait_timeout_while(m, Duration::from_millis(300), |m| m.turn == turn && m.state == State::Coming && m.here < m.want).unwrap_or_else(|e| e.into_inner()).0;
    if m.turn != turn || m.state != State::Coming {
        return;
    }
    if m.here < m.want {
        m.state = State::Missed;
    } else {
        m.state = State::Working;
        drop(m);
        work();
        m = meeting();
        m.state = State::Done;
    }
    MOVED.notify_all();
}
#[derive(Debug, PartialEq)]
pub enum Gathered {
    Done,
    /// Il manquait quelqu'un : à refaire.
    Missed,
    /// Il n'y a plus aucune fenêtre.
    Nobody,
}
/// `leader` : le fil qui fera le travail, s'il est là.
pub fn gather(leader: u32) -> Gathered {
    if gate().is_opening() {
        return Gathered::Missed;
    }
    let mut all: Vec<fenetres::Open> = vec![];
    for o in fenetres::open().into_iter().filter(|o| o.held) {
        if !all.iter().any(|a| a.thread == o.thread) {
            all.push(o);
        }
    }
    let Some(first) = all.iter().find(|o| o.thread == leader).or(all.first()) else { return Gathered::Nobody };
    let mut m = meeting();
    *m = Meeting { turn: m.turn + 1, leader: first.window, want: all.len(), here: 0, state: State::Coming };
    let turn = m.turn;
    for o in &all {
        if !fenetres::call(HWND(o.window as *mut _), turn) {
            m.state = State::Missed;
        }
    }
    m = MOVED.wait_timeout_while(m, Duration::from_millis(500), |m| m.state == State::Coming).unwrap_or_else(|e| e.into_inner()).0;
    if m.state == State::Coming {
        m.state = State::Missed;
        MOVED.notify_all();
    }
    m = MOVED.wait_while(m, |m| m.state == State::Working).unwrap_or_else(|e| e.into_inner());
    if m.state == State::Done { Gathered::Done } else { Gathered::Missed }
}

/// Cette fenêtre peut-elle se fermer tout de suite ? Sinon, elle le fera dès la fin du regard.
pub fn may_close(h: HWND) -> bool {
    let mut g = gate();
    let at = h.0 as isize;
    if g.looking.is_some_and(|t| t.elapsed() < MOST) {
        let later = std::thread::Builder::new().spawn(move || {
            drop(FREE.wait_timeout_while(gate(), MOST, |g| g.looking.is_some()));
            let _ = unsafe { PostMessageW(Some(HWND(at as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
        });
        if later.is_ok() {
            #[cfg(feature = "essai")]
            crate::say("fermeture : attend la fin du regard");
            return false;
        }
    }
    g.leaving.retain(|l| l.0 != at);
    g.leaving.push((at, Instant::now()));
    true
}
/// Elle se cache : avec Ctrl + W ou la croix d'un onglet, c'est le premier signe qu'elle se ferme. Ses morceaux sont encore tous là. Si un
/// regard est en cours, il se termine ici, et la fenêtre continue. Windows a besoin de ce fil pour finir : il répond en attendant.
pub fn hides(h: HWND) {
    closes(h);
    let looking = || gate().looking.is_some_and(|t| t.elapsed() < MOST);
    if !looking() {
        return;
    }
    let t = Instant::now();
    let _ = wait_inside();
    while looking() && t.elapsed() < MOST {
        let mut m = MSG::default();
        unsafe {
            // Ni la souris ni le clavier : seulement ce que Windows se dit à lui-même.
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE | PM_QS_POSTMESSAGE | PM_QS_SENDMESSAGE).as_bool() {
                if m.message == WM_QUIT {
                    PostQuitMessage(m.wParam.0 as i32);
                    return;
                }
                DispatchMessageW(&m);
            }
            MsgWaitForMultipleObjects(None, false, 10, QS_POSTMESSAGE | QS_SENDMESSAGE);
        }
    }
    #[cfg(feature = "essai")]
    crate::say(&format!("cachée : a attendu le regard {} ms", t.elapsed().as_millis()));
}
/// Attend dans la boucle que WinUI prévoit pour cela : elle sait continuer même au milieu d'une de ses propres réponses.
fn wait_inside() -> windows_core::Result<()> {
    let queue = DispatcherQueue::GetForCurrentThread()?;
    let end = queue.clone();
    std::thread::Builder::new()
        .spawn(move || {
            drop(FREE.wait_timeout_while(gate(), MOST, |g| g.looking.is_some()));
            let _ = end.EnqueueEventLoopExit();
        })
        .map_err(|_| windows_core::Error::empty())?;
    queue.RunEventLoop()
}
/// Elle se ferme, qu'on le lui ait demandé ou non.
pub fn closes(h: HWND) {
    let mut g = gate();
    let at = h.0 as isize;
    if !g.leaving.iter().any(|l| l.0 == at) {
        g.leaving.push((at, Instant::now()));
    }
}
#[cfg(feature = "essai")]
pub fn is_looking() -> bool {
    gate().looking.is_some()
}

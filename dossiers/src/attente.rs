//! Windows s'arrête net si on regarde ses morceaux pendant qu'une fenêtre de dossier se ferme. L'un attend donc toujours l'autre : une
//! fenêtre qu'on ferme pendant un regard se ferme juste après, et aucun regard ne commence tant qu'une fenêtre finit de partir.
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
}
static GATE: Mutex<Gate> = Mutex::new(Gate { looking: None, leaving: vec![], threads: vec![] });
static FREE: Condvar = Condvar::new();
/// Jamais plus : une fenêtre doit toujours finir par se fermer, même si Windows ne répond pas.
const MOST: Duration = Duration::from_secs(2);

fn gate() -> MutexGuard<'static, Gate> {
    GATE.lock().unwrap_or_else(|e| e.into_inner())
}
impl Gate {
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
pub static STAGE: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub fn stage(n: u32) {
    STAGE.store(n, std::sync::atomic::Ordering::SeqCst);
}
pub static LOOKS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub fn begin() -> Start {
    let mut g = gate();
    // Au-delà, plus personne ne viendra dire qu'il est fini.
    if g.looking.is_some_and(|t| t.elapsed() < Duration::from_secs(10)) {
        return Start::Already;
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
        // Un fil peut aussi servir à autre chose ensuite, et une fenêtre ne jamais passer en verre : on n'attend pas sans fin.
        let most = Duration::from_secs(if there.is_some() { 1 } else { 15 });
        busy |= t.alone.get_or_insert(now).elapsed() < most;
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
        if long.as_millis() > 300 || n % 500 == 0 || variant() == 0 {
            crate::say(&format!("regard {n} de {} : {long:.0?}", std::process::id()));
        }
    }
    let _ = t;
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
    let from = STAGE.load(std::sync::atomic::Ordering::SeqCst);
    let since = gate().looking.map(|t| t.elapsed().as_millis());
    let r = wait_inside();
    if r.is_err() {
        crate::say(&format!("boucle : {r:?} en {} ms", t.elapsed().as_millis()));
    }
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
    crate::say(&format!("cachée : a attendu le regard {} ms, étape {from} puis {}, commencé depuis {since:?}, fini {}", t.elapsed().as_millis(), STAGE.load(std::sync::atomic::Ordering::SeqCst), !looking()));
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

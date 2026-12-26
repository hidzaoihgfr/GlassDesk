//! Un fil qui guette le clavier, et rien d'autre : il répond toujours tout de suite. Windows lui montre chaque touche avant
//! tout le monde. Il en garde quelques-unes, laisse passer les autres telles quelles, et ne retient rien.
//!
//! Il ne demande jamais rien à un autre programme, pas même son nom, ni de mémoire, ni rien qu'un autre fil puisse tenir : sur un PC
//! surchargé, la réponse prend parfois des secondes. Windows, lui, n'attend pas : il s'occupe alors de la touche, et finit par
//! oublier ce fil.
use super::veille;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::channel;
use windows::core::PCWSTR;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::SystemInformation::GetTickCount;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Nos propres touches, pour les reconnaître au passage.
pub const MARK: usize = 0x474c4153;
/// Une touche qui n'existe sur aucun clavier. Glissée au milieu, elle empêche Windows de croire qu'une touche a été pressée seule.
/// Avec la touche Windows ou Alt, elle forme aussi un raccourci réservé à nos fenêtres : Windows laisse toujours passer devant
/// celle dont on vient de presser le raccourci.
pub const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
/// Une autre qui n'existe pas non plus, sans raccourci.
pub const QUIET: VIRTUAL_KEY = VIRTUAL_KEY(0x97);
/// Guetter aussi pendant un jeu, ou autre chose en plein écran ? Sinon, plus rien n'est écouté tant qu'il est devant.
pub static OVER: AtomicBool = AtomicBool::new(true);

/// Les minuteries : regarder s'il y a un jeu, et vérifier que la demande a bien été reçue.
const LOOK: usize = 1;
const CHECK: usize = 2;

/// Essais : ce que les fils du clavier ont vu et fait, pour comprendre un raté, et la plus longue attente d'une touche, en millisecondes.
#[cfg(feature = "essai")]
pub static TRACE: parking_lot::Mutex<(Vec<String>, u32)> = parking_lot::Mutex::new((vec![], 0));
#[cfg(feature = "essai")]
pub fn trace(what: String) {
    let mut t = TRACE.lock();
    if t.0.len() > 300 {
        t.0.drain(..200);
    }
    t.0.push(what);
}
/// Essais : cette touche est passée par ce fil. `r` : 1 s'il l'a gardée.
#[cfg(feature = "essai")]
pub fn noted(who: &str, w: WPARAM, l: LPARAM, r: LRESULT) {
    let k = unsafe { &*(l.0 as *const KBDLLHOOKSTRUCT) };
    let spent = unsafe { GetTickCount() }.wrapping_sub(k.time) as i32;
    let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
    trace(format!("{who} : touche {:x} {}{}, {} en {spent} ms", k.vkCode, if down { "pressée" } else { "relâchée" }, if k.dwExtraInfo == MARK { " par nous" } else { "" }, if r.0 == 1 { "gardée" } else { "passée" }));
    let mut t = TRACE.lock();
    t.1 = t.1.max(spent.clamp(0, 60_000) as u32);
}

/// Presse et relâche des touches, à la place de la personne. Sans demander de mémoire : un autre fil pourrait la faire attendre.
pub fn press(keys: &[(VIRTUAL_KEY, bool)]) {
    let mut all = [INPUT::default(); 8];
    let n = keys.len().min(all.len());
    for (to, (k, up)) in all.iter_mut().zip(keys) {
        let mut f = if *up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
        if matches!(*k, VK_LWIN | VK_RWIN | VK_RMENU) {
            f |= KEYEVENTF_EXTENDEDKEY;
        }
        // La place d'Alt sur le clavier : des jeux ne regardent qu'elle.
        let place = if matches!(*k, VK_LMENU | VK_RMENU) { 0x38 } else { 0 };
        *to = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: *k, wScan: place, dwFlags: f, dwExtraInfo: MARK, ..Default::default() } } };
    }
    let _n = unsafe { SendInput(&all[..n], std::mem::size_of::<INPUT>() as i32) };
    #[cfg(feature = "essai")]
    trace(format!("envoyé {_n} sur {n}"));
}

/// Le fil d'une fenêtre travaille depuis trop longtemps. Les deux heures viennent d'une horloge grossière : `since` peut même
/// être un peu plus tard que `now`.
fn is_stuck(since: u32, now: u32) -> bool {
    since != 0 && now.wrapping_sub(since) as i32 > 700
}

/// Cette touche a-t-elle été pressée il y a trop longtemps ? Windows s'en est alors déjà occupé. Au-delà d'une minute, c'est un
/// programme qui presse des touches avec une heure à lui : elle ne veut rien dire.
fn is_old(pressed: u32, now: u32) -> bool {
    (250..60_000).contains(&now.wrapping_sub(pressed))
}

/// Ce que le fil du clavier demande à une de nos fenêtres. Chaque demande a un numéro : on sait ainsi si la dernière a été reçue.
/// Sinon, c'est que cette fenêtre est figée, et Windows s'en charge à sa place.
pub struct Line {
    /// La fenêtre à qui parler, et celle du fil du clavier.
    window: AtomicIsize,
    mine: AtomicIsize,
    /// Est-elle en état de répondre ?
    pub ready: AtomicBool,
    /// Depuis quand son fil travaille, sans écouter. Zéro : il écoute.
    busy: AtomicU32,
    /// La dernière demande faite, la dernière reçue, et la dernière abandonnée.
    asked: AtomicU32,
    taken: AtomicU32,
    dropped: AtomicU32,
    /// Une touche est arrivée trop tard : Windows a pu oublier ce fil.
    late: AtomicBool,
}
impl Line {
    pub const fn new() -> Line {
        Line { window: AtomicIsize::new(0), mine: AtomicIsize::new(0), ready: AtomicBool::new(false), busy: AtomicU32::new(0), asked: AtomicU32::new(0), taken: AtomicU32::new(0), dropped: AtomicU32::new(0), late: AtomicBool::new(false) }
    }
    /// Trop tard pour cette touche, pressée à cette heure-là ? Elle reste alors à Windows.
    pub fn is_late(&self, pressed: u32) -> bool {
        let late = is_old(pressed, unsafe { GetTickCount() });
        if late {
            self.late.store(true, Relaxed);
        }
        late
    }
    pub fn tell(&self, message: u32, w: usize, l: isize) -> bool {
        unsafe { PostMessageW(Some(HWND(self.window.load(Relaxed) as *mut _)), message, WPARAM(w), LPARAM(l)) }.is_ok()
    }
    /// Confie une demande à la fenêtre. `false` : elle ne peut pas répondre, la demande reste à Windows.
    pub fn ask(&self, message: u32, what: usize, wait: u32) -> bool {
        unsafe {
            if !self.ready.load(Relaxed) || is_stuck(self.busy.load(Relaxed), GetTickCount()) {
                return false;
            }
            let n = self.asked.fetch_add(1, Relaxed) + 1;
            let sent = self.tell(message, what, n as isize);
            if sent {
                SetTimer(Some(HWND(self.mine.load(Relaxed) as *mut _)), CHECK, wait, None);
            } else {
                // Personne à qui parler : Windows s'en charge tout de suite, il n'y a rien à vérifier.
                self.taken.store(n, Relaxed);
            }
            sent
        }
    }
    /// La fenêtre a reçu cette demande. `false` : trop tard, Windows s'en est chargé.
    pub fn take(&self, n: u32) -> bool {
        self.taken.store(n, Relaxed);
        n > self.dropped.load(Relaxed)
    }
    /// La dernière demande n'a pas été reçue : elle est abandonnée, une seule fois.
    fn lose(&self) -> bool {
        let n = self.asked.load(Relaxed);
        self.taken.load(Relaxed) < n && self.dropped.swap(n, Relaxed) < n
    }
    /// Son fil se met au travail, ou écoute de nouveau.
    pub fn work(&self, on: bool) {
        self.busy.store(if on { unsafe { GetTickCount() | 1 } } else { 0 }, Relaxed);
    }
}

/// Le fil d'une fenêtre s'arrête, même sur une erreur : dès cet instant, plus rien ne lui est demandé. À créer en dernier.
pub struct Deaf(pub &'static Line);
impl Drop for Deaf {
    fn drop(&mut self) {
        self.0.ready.store(false, Relaxed);
    }
}

/// Une fenêtre qui n'a rien de particulier à répondre.
pub unsafe extern "system" fn plain(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, w, l)
}

/// Ce qu'on guette, et pour quelle fenêtre.
#[derive(Clone, Copy)]
pub struct Ear {
    /// Le nom de la fenêtre invisible de ce fil.
    pub class: PCWSTR,
    pub line: &'static Line,
    pub on_key: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
    pub on_message: unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT,
    /// On cesse de guetter : ce qui était tenu ne compte plus.
    pub forget: fn(),
    /// Quatre fois par seconde. `true` : le clavier est guetté.
    pub look: fn(bool),
    /// La fenêtre est figée : à Windows de répondre.
    pub give_up: fn(),
    pub leave: fn(),
}
// Le nom est un texte du programme lui-même : il ne bouge jamais.
unsafe impl Send for Ear {}

/// Guette, tant qu'on le garde.
pub struct Guard {
    thread: u32,
    join: Option<std::thread::JoinHandle<()>>,
}

impl Guard {
    pub fn start(window: HWND, ear: Ear) -> Guard {
        ear.line.window.store(window.0 as isize, Relaxed);
        let (ok, made) = channel();
        let join = std::thread::spawn(move || unsafe {
            let ear = { ear };
            let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
            let mut m = MSG::default();
            let _ = PeekMessageW(&mut m, None, 0, 0, PM_NOREMOVE);
            let me = GetModuleHandleW(None).ok().map(|m| m.into());
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(ear.on_message), hInstance: me.unwrap_or_default(), lpszClassName: ear.class, ..Default::default() });
            let mine = CreateWindowExW(WINDOW_EX_STYLE(0), ear.class, None, WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, me, None).unwrap_or_default();
            ear.line.mine.store(mine.0 as isize, Relaxed);
            let _ = ok.send(GetCurrentThreadId());
            let mut hook: Option<HHOOK> = None;
            let mut seen = GetTickCount();
            let mut look = |hook: &mut Option<HHOOK>| {
                let now = GetTickCount();
                // Au réveil du PC, Windows a pu oublier ce fil : on se représente.
                let slept = now.wrapping_sub(std::mem::replace(&mut seen, now)) > 5000;
                let full = !OVER.load(Relaxed) && veille::is_full();
                let late = ear.line.late.swap(false, Relaxed);
                if full || slept || late {
                    if let Some(h) = hook.take() {
                        let _ = UnhookWindowsHookEx(h);
                        // Trop lent une fois, il se représente aussitôt : ce qui est tenu l'est encore.
                        if full || slept {
                            (ear.forget)();
                        }
                    }
                }
                if !full && hook.is_none() {
                    *hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(ear.on_key), me, 0).ok();
                }
                (ear.look)(hook.is_some());
            };
            look(&mut hook);
            SetTimer(Some(mine), LOOK, 250, None);
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                match (m.message, m.wParam.0) {
                    (WM_TIMER, LOOK) => look(&mut hook),
                    (WM_TIMER, CHECK) => {
                        let _ = KillTimer(Some(mine), CHECK);
                        if ear.line.lose() {
                            (ear.give_up)();
                        }
                    }
                    _ => drop(DispatchMessageW(&m)),
                }
            }
            let _ = DestroyWindow(mine);
            if let Some(h) = hook {
                let _ = UnhookWindowsHookEx(h);
            }
            // Une demande attendait encore : elle ne se perd pas, Windows s'en charge.
            if ear.line.lose() {
                (ear.give_up)();
            }
            (ear.forget)();
            (ear.leave)();
        });
        Guard { thread: made.recv().unwrap_or_default(), join: Some(join) }
    }
}
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        if let Some(j) = self.join.take() {
            let _ = j.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_a_stuck_window() {
        // Elle écoute, ou travaille depuis peu, y compris « depuis tout à l'heure plus un ».
        assert!(!is_stuck(0, 5_000_000) && !is_stuck(1_001, 1_000) && !is_stuck(1_001, 1_001) && !is_stuck(1_001, 1_600));
        assert!(is_stuck(1_001, 2_000));
        // Cette horloge repart de zéro tous les quarante-neuf jours.
        assert!(!is_stuck(u32::MAX, 100) && is_stuck(u32::MAX, 900));
    }

    #[test]
    fn knows_an_old_key() {
        assert!(!is_old(1000, 1000) && !is_old(1000, 1200) && is_old(1000, 1300) && is_old(1000, 4200));
        // L'horloge de Windows avance par à-coups : une touche semble parfois venir du futur.
        assert!(!is_old(1016, 1000));
        // Une heure qui ne veut rien dire.
        assert!(!is_old(0, 5_000_000));
        assert!(is_old(u32::MAX - 100, 300));
    }

    #[test]
    fn gives_up_only_once() {
        let l = Line::new();
        assert!(!l.lose());
        l.asked.store(1, Relaxed);
        assert!(l.lose() && !l.lose());
        // Reçue trop tard, elle ne compte plus ; la suivante, si.
        assert!(!l.take(1) && !l.lose());
        l.asked.store(2, Relaxed);
        assert!(l.take(2) && !l.lose());
    }
}

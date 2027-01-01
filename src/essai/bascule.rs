//! Alt + Tab : les mêmes fenêtres et les mêmes gestes que celui de Windows, qui doit revenir dès que le nôtre ne répond plus.
use super::menu::*;
use super::*;
use crate::win::alttab::WATCHING;
use crate::win::bascule::{FALL, FREEZE, SEEN};
use windows::core::PCWSTR;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

// ---------------- Des fenêtres de couleur ----------------

pub(super) struct Paper {
    h: isize,
    /// Les touches reçues, et si un menu s'y est ouvert.
    heard: Arc<parking_lot::Mutex<Vec<String>>>,
}
impl Paper {
    pub(super) fn new(name: &str, color: u32, at: [i32; 4]) -> Paper {
        Paper::with(name, color, at, WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW | WS_VISIBLE, None)
    }
    fn with(name: &str, color: u32, [x, y, w, h]: [i32; 4], ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, owner: Option<&Paper>) -> Paper {
        thread_local!(static HEARD: std::cell::RefCell<Arc<parking_lot::Mutex<Vec<String>>>> = Default::default());
        unsafe extern "system" fn on(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            let say = |t: String| HEARD.with(|s| s.borrow().lock().push(t));
            match m {
                WM_KEYDOWN | WM_SYSKEYDOWN => say(format!("touche {:#x}", w.0)),
                WM_ENTERMENULOOP => say("menu".into()),
                WM_CLOSE => {
                    let _ = DestroyWindow(h);
                    PostQuitMessage(0);
                    return LRESULT(0);
                }
                _ => {}
            }
            DefWindowProcW(h, m, w, l)
        }
        let heard: Arc<parking_lot::Mutex<Vec<String>>> = Default::default();
        let (log, owner, title) = (heard.clone(), owner.map(|o| o.h), win::wide(name));
        let class = win::wide(&format!("GlassDeskPapier{color:x}"));
        let (ok, made) = channel();
        std::thread::spawn(move || unsafe {
            HEARD.with(|s| *s.borrow_mut() = log);
            let me = GetModuleHandleW(None).unwrap_or_default();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on), hInstance: me.into(), lpszClassName: PCWSTR(class.as_ptr()), hbrBackground: CreateSolidBrush(COLORREF(color)), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), hIcon: LoadIconW(None, IDI_INFORMATION).unwrap_or_default(), ..Default::default() });
            let h = CreateWindowExW(ex, PCWSTR(class.as_ptr()), PCWSTR(title.as_ptr()), style, x, y, w, h, owner.map(|o| HWND(o as *mut _)), None, Some(me.into()), None).unwrap_or_default();
            send(INPUT { r#type: INPUT_MOUSE, ..Default::default() });
            let _ = SetForegroundWindow(h);
            let _ = ok.send(h.0 as isize);
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        });
        let h = made.recv().unwrap_or_default();
        pause(350);
        Paper { h, heard }
    }
    pub(super) fn window(&self) -> HWND {
        HWND(self.h as *mut _)
    }
    fn is_front(&self) -> bool {
        front() == self.window()
    }
    pub(super) fn come(&self) {
        unsafe { SwitchToThisWindow(self.window(), true) };
        soon(1500, || self.is_front());
        pause(250);
    }
    fn news(&self) -> Vec<String> {
        std::mem::take(&mut *self.heard.lock())
    }
}
impl Drop for Paper {
    fn drop(&mut self) {
        let _ = unsafe { PostMessageW(Some(self.window()), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

// ---------------- Les deux panneaux ----------------

fn panel() -> HWND {
    unsafe { FindWindowW(w!("GlassDeskBascule"), None) }.unwrap_or_default()
}
fn ours() -> bool {
    let h = panel();
    !h.is_invalid() && unsafe { IsWindowVisible(h) }.as_bool()
}
/// Celui de Windows, quand il est affiché.
fn theirs() -> Option<HWND> {
    visible().into_iter().find(|h| describe(*h).ends_with("XamlExplorerHostIslandWindow / Task Switching"))
}
/// Les noms qu'il montre, dans l'ordre.
fn their_names() -> Vec<String> {
    let read = || -> windows::core::Result<Vec<String>> {
        unsafe {
            let a: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL)?;
            let Some(h) = theirs() else { return Ok(vec![]) };
            let c = a.CreatePropertyCondition(UIA_ControlTypePropertyId, &windows::Win32::System::Variant::VARIANT::from(UIA_ListItemControlTypeId.0))?;
            let all = a.ElementFromHandle(h)?.FindAll(TreeScope_Descendants, &c)?;
            (0..all.Length()?).map(|i| Ok(all.GetElement(i)?.CurrentName()?.to_string())).collect()
        }
    };
    // Il met un moment à se décrire.
    let mut v = vec![];
    for _ in 0..6 {
        v = read().unwrap_or_else(|e| vec![e.to_string()]);
        if v.len() > 1 {
            break;
        }
        pause(250);
    }
    v
}
fn state() -> String {
    SEEN.lock().0.clone()
}
/// Attend que le panneau en soit là.
fn is(what: &str) -> bool {
    soon(3500, || state().contains(what)).is_some()
}
fn chosen(name: &str) -> bool {
    is(&format!("choix={name} "))
}
fn our_names() -> Vec<String> {
    state().split_once(" parmi ").map(|(_, l)| l.split(" | ").map(String::from).collect()).unwrap_or_default()
}
fn down(k: VIRTUAL_KEY) {
    key(k, false);
    pause(22);
}
fn up(k: VIRTUAL_KEY) {
    key(k, true);
    pause(22);
}
fn tap(k: VIRTUAL_KEY) {
    down(k);
    up(k);
}
/// Alt, puis Tab : le panneau reste ouvert tant qu'Alt n'est pas relâché.
fn open() -> Option<u128> {
    down(VK_LMENU);
    let t = Instant::now();
    tap(VK_TAB);
    soon(2500, ours).map(|_| t.elapsed().as_millis())
}
/// Relâche Alt, et attend que le panneau s'en aille.
fn release() -> Option<u128> {
    up(VK_LMENU);
    let t = soon(2500, || !ours());
    pause(200);
    t
}
fn ready() -> Option<Duration> {
    until(12, || WATCHING.load(Ordering::Relaxed) && crate::win::alttab::LINE.ready.load(Ordering::Relaxed))
}
/// Celui de Windows répond-il ?
fn theirs_too(when: &str) {
    down(VK_LMENU);
    tap(VK_TAB);
    let t = soon(3000, || theirs().is_some());
    let mine = ours();
    tap(VK_ESCAPE);
    up(VK_LMENU);
    soon(2000, || theirs().is_none());
    pause(400);
    check(t.is_some() && !mine, &format!("{when} : celui de Windows s'ouvre, en {t:?} ms"));
}

pub fn run(part: &str) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    kill(&["wsl.exe"]);
    if part == "modeste" {
        return modest();
    }
    let shared = settings(Look::Island, true);
    shared.config.lock().tab = true;
    // Sur ces machines, le menu de Windows s'ouvre parfois tout seul, et garde la main.
    tidy();
    // La toute première fois, celui de Windows met une seconde à s'ouvrir : cela fausserait les mesures.
    down(VK_LMENU);
    tap(VK_TAB);
    soon(4000, || theirs().is_some());
    pause(600);
    tap(VK_ESCAPE);
    up(VK_LMENU);
    pause(500);
    let desk = Desk::start(shared.clone());
    let t = ready();
    check(t.is_some(), &format!("prêt en {t:?}"));
    match part {
        "gestes" => gestures(&shared, &desk)?,
        "secours" => rescue(&shared, &desk)?,
        "vitrine" => showcase(&shared, &desk)?,
        _ => over_games()?,
    }
    super::menu::prompt();
    desk.close();
    if part == "secours" {
        after()?;
    }
    Ok(())
}

fn papers() -> [Paper; 3] {
    [Paper::new("Alpha", 0x3030c0, [30, 30, 460, 330]), Paper::new("Bravo", 0x30a030, [110, 90, 520, 360]), Paper::new("Charlie", 0xc06030, [220, 160, 380, 440])]
}

/// Les deux montrent-ils les mêmes fenêtres, dans le même ordre ? `wanted` : celui que Windows a montré sur les photos, parce
/// qu'il ne se laisse pas toujours lire.
fn compare(shared: &Shared, desk: &Desk, what: &str, n: u8, wanted: &[&str], stage: impl Fn()) {
    let turn = |on: bool| {
        shared.config.lock().tab = on;
        desk.dress();
        if on { ready().is_some() } else { soon(3000, || !WATCHING.load(Ordering::Relaxed)).is_some() }
    };
    stage();
    turn(false);
    pause(300);
    down(VK_LMENU);
    tap(VK_TAB);
    soon(2500, || theirs().is_some());
    pause(900);
    // Depuis un fil tout neuf : il garde sinon un souvenir de l'ouverture d'avant.
    let a = std::thread::spawn(|| {
        let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        their_names()
    })
    .join()
    .unwrap_or_default();
    photo(&format!("91-celui-de-windows-{n}"));
    if a.len() < 3 {
        info(&format!("Windows ne dit pas ce qu'il montre : {a:?}"));
    }
    tap(VK_ESCAPE);
    up(VK_LMENU);
    pause(500);
    turn(true);
    stage();
    pause(300);
    let up = open();
    is("montré=100");
    let b = our_names();
    picture(&format!("92-le-notre-{n}"));
    tap(VK_ESCAPE);
    release();
    // Les fenêtres de la machine, ouvertes avant GlassDesk, ne comptent pas : il n'a pas pu les voir passer.
    let mine = |v: Vec<String>| v.into_iter().filter(|n| ["Alpha", "Bravo", "Charlie", "Dessus", "Outil", "Cachée", "Fille"].iter().any(|k| n.starts_with(k))).collect::<Vec<_>>();
    let (a, b) = (mine(a), mine(b));
    info(&format!("Windows : {a:?}"));
    info(&format!("GlassDesk : {b:?}, {}", state().split(" parmi").next().unwrap_or_default()));
    check(up.is_some() && b == wanted && (a.is_empty() || a == b), &format!("{what} : les mêmes {} fenêtres, dans le même ordre", b.len()));
}

fn gestures(shared: &Arc<Shared>, desk: &Desk) -> Result<()> {
    let [a, b, c] = papers();
    println!("--- les gestes");
    mouse_to(700, 600);
    let t = open();
    let whole = is("montré=100");
    check(t.is_some() && whole && front() == panel(), &format!("Alt + Tab : ouvert en {t:?} ms, devant tout ({:?} ms depuis Tab, d'après lui)", SEEN.lock().1.last()));
    check(chosen("Bravo") && our_names().first().is_some_and(|n| n == "Charlie"), &format!("la fenêtre d'avant est déjà choisie : {}", state()));
    pause(500);
    photo("90-alt-tab");
    tap(VK_TAB);
    check(chosen("Alpha"), "Tab avance");
    down(VK_LSHIFT);
    tap(VK_TAB);
    check(chosen("Bravo"), "Maj + Tab recule");
    tap(VK_TAB);
    tap(VK_TAB);
    up(VK_LSHIFT);
    check(state().contains(&format!("choix={} ", our_names().last().cloned().unwrap_or_default())), "et de la première à la dernière");
    tap(VK_RIGHT);
    tap(VK_RIGHT);
    check(chosen("Bravo"), "les flèches aussi");
    // Une touche tapée pendant ce temps n'atteint aucune fenêtre.
    (a.news(), b.news(), c.news());
    write("xyz");
    let t = release();
    check(t.is_some() && soon(1500, || b.is_front()).is_some(), &format!("Alt relâché : Bravo est devant, le panneau parti en {t:?} ms"));
    let heard = [a.news(), b.news(), c.news()];
    check(heard.iter().all(|h| !h.iter().any(|t| t == "menu" || ["0x58", "0x59", "0x5a"].iter().any(|k| t.contains(k)))), &format!("aucune touche n'est allée ailleurs, aucun menu ne s'est ouvert : {heard:?}"));

    // Pour être sûr que ces fenêtres le diraient.
    b.news();
    tap(VK_LMENU);
    pause(250);
    let heard = b.news();
    tap(VK_ESCAPE);
    pause(150);
    check(heard.iter().any(|t| t == "menu"), &format!("Alt tout seul, lui, ouvre bien leur menu : {heard:?}"));
    b.news();

    println!("--- Échap");
    open();
    tap(VK_TAB);
    tap(VK_ESCAPE);
    let gone = soon(2000, || !ours());
    let back = soon(1000, || b.is_front());
    up(VK_LMENU);
    pause(300);
    let heard = b.news();
    check(gone.is_some() && back.is_some() && b.is_front() && !heard.iter().any(|t| t == "menu"), &format!("Échap annule : Bravo reste devant, sans menu ouvert ({heard:?})"));

    println!("--- un appui bref");
    let n = SEEN.lock().1.len();
    let (mut right, mut late, mut seen) = (0, vec![], false);
    for i in 0..10 {
        // D'une fenêtre à l'autre, toujours les deux mêmes.
        let to = if i % 2 == 0 { &c } else { &b };
        key(VK_LMENU, false);
        pause(18);
        key(VK_TAB, false);
        pause(12);
        key(VK_TAB, true);
        pause(8);
        key(VK_LMENU, true);
        let t = soon(1500, || {
            seen |= ours();
            to.is_front()
        });
        right += t.is_some() as i32;
        late.extend(t);
        pause(260);
    }
    // La plus récente avant Bravo était Charlie.
    check(right == 10 && !seen && SEEN.lock().1.len() == n, &format!("dix appuis brefs : {right} fois la bonne fenêtre, en {late:?} ms, sans rien montrer"));
    let heard = [b.news(), c.news()];
    check(!heard.iter().flatten().any(|t| t == "menu"), "et sans ouvrir de menu");

    // Deux de suite, sans souffler : on revient où l'on était.
    let from = front();
    let n = SEEN.lock().1.len();
    for _ in 0..2 {
        key(VK_LMENU, false);
        key(VK_TAB, false);
        pause(6);
        key(VK_TAB, true);
        key(VK_LMENU, true);
        pause(24);
    }
    let t = soon(1000, || front() == from);
    pause(250);
    check(t.is_some() && front() == from && SEEN.lock().1.len() == n, &format!("deux appuis en soixante millièmes de seconde : retour en {t:?} ms à {}", describe(front())));
    // Tab gardé un peu trop longtemps : la fenêtre qui arrive n'en reçoit rien.
    (b.news(), c.news());
    key(VK_LMENU, false);
    pause(20);
    key(VK_TAB, false);
    pause(30);
    key(VK_LMENU, true);
    for _ in 0..4 {
        pause(35);
        key(VK_TAB, false);
    }
    key(VK_TAB, true);
    pause(300);
    let heard = [b.news(), c.news()];
    check(!heard.iter().flatten().any(|t| t == "touche 0x9"), &format!("Tab encore tenu après Alt : rien dans la fenêtre qui arrive ({heard:?})"));
    tap(VK_TAB);
    pause(200);
    check([b.news(), c.news()].iter().flatten().any(|t| t == "touche 0x9"), "et un vrai Tab, ensuite, y arrive bien");

    println!("--- la souris");
    a.come();
    b.come();
    open();
    is("montré=100");
    let at = SEEN.lock().2.clone();
    let i = our_names().iter().position(|n| n == "Charlie").unwrap_or(0);
    let (x, y) = at.get(i).copied().unwrap_or_default();
    go(x, y);
    pause(500);
    photo("93-la-souris");
    check(chosen("Alpha"), "la souris qui passe ne change pas le choix du clavier");
    button(MOUSEEVENTF_LEFTDOWN, 0);
    pause(60);
    button(MOUSEEVENTF_LEFTUP, 0);
    let t = soon(1500, || c.is_front());
    let gone = soon(2000, || !ours());
    up(VK_LMENU);
    pause(300);
    check(t.is_some() && gone.is_some() && c.is_front(), &format!("un clic y va, en {t:?} ms, et relâcher Alt ne change plus rien"));
    b.come();
    open();
    is("montré=100");
    mouse_to(60, 45);
    pause(120);
    button(MOUSEEVENTF_LEFTDOWN, 0);
    pause(60);
    button(MOUSEEVENTF_LEFTUP, 0);
    let t = soon(2000, || !ours());
    up(VK_LMENU);
    pause(400);
    check(t.is_some(), &format!("un clic à côté le referme : {t:?} ms, devant {}", describe(front())));

    println!("--- les cas délicats");
    unsafe {
        a.come();
        c.come();
        let _ = ShowWindow(c.window(), SW_MAXIMIZE);
        pause(500);
        let _ = ShowWindow(c.window(), SW_MINIMIZE);
        // Windows met alors devant celle d'avant.
        soon(1500, || a.is_front());
        pause(500);
        open();
        check(chosen("Charlie"), "réduite, elle garde sa place dans la liste");
        photo("94-une-fenetre-reduite");
        release();
        let t = soon(2000, || c.is_front() && !IsIconic(c.window()).as_bool());
        check(t.is_some() && IsZoomed(c.window()).as_bool(), &format!("elle revient en grand, comme avant : {t:?} ms"));
        let _ = ShowWindow(c.window(), SW_RESTORE);
        pause(400);
        // Une boîte de dialogue : la liste montre sa fenêtre, et on revient dans la boîte.
        b.come();
        let d = Paper::with("Dialogue de Bravo", 0x40c0e0, [300, 220, 330, 200], WS_EX_DLGMODALFRAME, WS_POPUP | WS_CAPTION | WS_SYSMENU | WS_VISIBLE, Some(&b));
        let _ = EnableWindow(b.window(), false);
        a.come();
        open();
        let shows = chosen("Bravo") && !our_names().iter().any(|n| n.contains("Dialogue"));
        release();
        check(shows && soon(1500, || d.is_front()).is_some(), "une boîte de dialogue : la liste montre sa fenêtre, et on y revient");
        let _ = EnableWindow(b.window(), true);
        drop(d);
        pause(400);
        // Depuis le bureau, on revient à la dernière.
        c.come();
        SwitchToThisWindow(FindWindowW(w!("Progman"), None).unwrap_or_default(), true);
        pause(500);
        open();
        let shows = chosen("Charlie");
        release();
        check(shows && soon(1500, || c.is_front()).is_some(), "depuis le bureau, on revient à la dernière utilisée");
    }

    println!("--- les raccourcis de Windows restent à lui");
    down(VK_LCONTROL);
    down(VK_LMENU);
    tap(VK_TAB);
    up(VK_LMENU);
    up(VK_LCONTROL);
    let t = soon(2500, || theirs().is_some());
    check(t.is_some() && !ours(), "Ctrl + Alt + Tab");
    tap(VK_ESCAPE);
    pause(600);
    keys("win+tab");
    let t = soon(3500, || describe(front()).starts_with("explorer.exe / Xaml"));
    check(t.is_some() && !ours(), &format!("Windows + Tab, en {t:?} ms : {}", describe(front())));
    tap(VK_ESCAPE);
    pause(900);

    println!("--- depuis le menu de Windows, qui ne laisse passer que le sien");
    for brief in [false, true] {
        a.come();
        // La vue des tâches, en se fermant, rend parfois l'avant-plan à une autre, un instant après.
        for _ in 0..4 {
            b.come();
            pause(500);
            if b.is_front() {
                break;
            }
        }
        crate::win::touche::theirs(false);
        let there = soon(3000, super::menu::theirs);
        pause(900);
        info(&format!("ouvert en {there:?} ms : {}", describe(front())));
        if brief {
            keys("alt+tab");
        } else {
            down(VK_LMENU);
            tap(VK_TAB);
            let t = soon(3000, || theirs().is_some());
            picture("88-depuis-le-menu-de-windows");
            check(t.is_some() && !ours(), &format!("celui de Windows s'ouvre par-dessus, en {t:?} ms"));
            up(VK_LMENU);
        }
        // C'est Windows qui choisit : la dernière fenêtre, ou celle d'avant si son menu s'est refermé dès l'appui sur Alt.
        let t = soon(2000, || [&a, &b, &c].iter().any(|w| w.is_front()));
        // Il lui faut un instant pour se refermer.
        let shut = soon(2000, || !super::menu::theirs());
        check(t.is_some() && shut.is_some(), &format!("{} : on revient à une fenêtre, en {t:?} ms : {}", if brief { "un appui bref" } else { "Alt relâché" }, describe(front())));
        tidy();
    }

    println!("--- le menu Démarrer ouvert, puis l'écran de veille");
    b.come();
    let up_ = super::menu::open();
    let t = open();
    is("montré=100");
    let menu = super::menu::ours();
    photo("95-pendant-le-menu");
    release();
    check(up_ && t.is_some() && !menu, "le menu s'efface devant Alt + Tab");
    crate::win::economiseur::start(false);
    soon(4000, crate::win::economiseur::is_on);
    pause(1500);
    keys("alt+tab");
    check(soon(3000, || !crate::win::economiseur::is_on()).is_some(), "l'écran de veille s'en va");
    pause(900);

    println!("--- comme celui de Windows");
    compare(shared, desk, "trois fenêtres", 1, &["Charlie", "Bravo", "Alpha"], || {
        a.come();
        b.come();
        c.come();
    });
    let above = Paper::with("Dessus", 0x20c0c0, [560, 40, 380, 300], WS_EX_TOPMOST, WS_OVERLAPPEDWINDOW | WS_VISIBLE, None);
    let tool = Paper::with("Outil", 0x808080, [600, 380, 220, 160], WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW | WS_VISIBLE, None);
    let hidden = Paper::with("Cachée", 0x101010, [0, 0, 100, 100], WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW, None);
    let one = Paper::with("Fille un", 0x9040c0, [500, 300, 320, 220], WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW | WS_VISIBLE, Some(&hidden));
    let two = Paper::with("Fille deux", 0xc09040, [540, 340, 320, 220], WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW | WS_VISIBLE, Some(&hidden));
    compare(shared, desk, "outils, dialogues et fenêtres cachées", 2, &["Bravo", "Alpha", "Fille deux", "Fille un", "Dessus", "Charlie"], || {
        above.come();
        tool.come();
        one.come();
        two.come();
        a.come();
        b.come();
    });
    drop((above, tool, one, two, hidden));
    pause(500);

    println!("--- au repos, et beaucoup de fenêtres");
    let l = load(Duration::from_secs(3));
    check(l < 3.0, &format!("fermé, il ne coûte presque rien : {l:.1} % d'un cœur"));
    let many: Vec<Paper> = (0..21).map(|i| Paper::new(&format!("Fenêtre {}", i + 1), 0x203040 + 0x0a1206 * i as u32, [20 + 24 * i, 20 + 16 * i, 300 + 37 * (i % 7), 240 + 53 * (i % 4)])).collect();
    let n = SEEN.lock().1.len();
    let t = open();
    is("montré=100");
    pause(400);
    photo("96-beaucoup-de-fenetres");
    check(t.is_some() && our_names().len() >= 24 && chosen("Fenêtre 20"), &format!("{} fenêtres, ouvert en {:?} ms", our_names().len(), SEEN.lock().1.get(n)));
    tap(VK_DOWN);
    tap(VK_UP);
    check(chosen("Fenêtre 20"), "les flèches vont d'une rangée à l'autre");
    // Une fenêtre qui se ferme pendant ce temps ne gêne pas.
    drop(many);
    pause(700);
    release();
    pause(500);
    check(!ours(), &format!("toutes fermées pendant ce temps : devant, {}", describe(front())));

    println!("--- un grand écran, et tout agrandi à 150 %");
    super::musique::size(1920, 1080);
    pause(2500);
    let d = Paper::new("Delta", 0x705030, [500, 200, 1100, 700]);
    let _note = std::process::Command::new("notepad.exe").spawn();
    pause(2500);
    let _ = std::process::Command::new("explorer.exe").arg("C:\\Windows").spawn();
    pause(3500);
    // Des titres que la police de Windows ne sait pas écrire.
    let _hero = Paper::new("僕のヒーローアカデミア - YouTube", 0x604020, [300, 300, 900, 560]);
    let _star = Paper::new("★ lofi 방탄소년단 │ 原神", 0x204060, [900, 120, 640, 800]);
    d.come();
    a.come();
    open();
    is("montré=100");
    pause(700);
    photo("97-grand-ecran");
    release();
    if zoom(2) {
        b.come();
        a.come();
        open();
        is("montré=100");
        pause(500);
        photo("98-agrandi");
        let i = our_names().iter().position(|n| n == "Bravo").unwrap_or(0);
        let (x, y) = SEEN.lock().2.get(i).copied().unwrap_or_default();
        click(x, y, false);
        up(VK_LMENU);
        check(soon(1500, || b.is_front()).is_some(), "à 150 %, les clics tombent juste");
        zoom(0);
    }
    kill(&["notepad.exe"]);
    super::musique::size(1024, 768);
    pause(2000);
    Ok(())
}

/// Pour les photos : de vraies applications, sur un grand écran, devant deux fonds différents.
fn showcase(shared: &Arc<Shared>, desk: &Desk) -> Result<()> {
    super::musique::size(1920, 1080);
    pause(2500);
    // D'habitude, c'est l'icône près de l'horloge qui le dit au fond.
    desk.fond.order(crate::win::fond::Order::Desk);
    // Les fenêtres de cette machine n'ont rien à faire sur la photo.
    for h in crate::win::ouvertes::all() {
        let _ = unsafe { ShowWindow(h, SW_HIDE) };
    }
    let run = |what: &str, args: &[&str]| {
        let _ = std::process::Command::new(what).args(args).spawn();
        pause(4200);
        front()
    };
    let edge = |page: &str| run("C:\\Program Files (x86)\\Microsoft\\Edge\\Application\\msedge.exe", &["--no-first-run", "--force-dark-mode", "--new-window", page]);
    let song = "data:text/html,<title>Kavinsky%20-%20Nightcall</title><body%20style='background:%23101216;color:%23f4f5f7;font:600%2064px%20Segoe%20UI;padding:90px'>Nightcall<br><span%20style='font:28px%20Segoe%20UI;color:%23999'>Kavinsky</span>";
    let all = [run("explorer.exe", &["ms-settings:personalization"]), run("explorer.exe", &["C:\\Windows"]), run("explorer.exe", &["ms-calculator:"]), edge("https://github.com/hidzaoihgfr/GlassDesk"), edge(song)];
    // Les autres sont réduites : le fond se voit, et leurs aperçus restent.
    for h in &all[..4] {
        let _ = unsafe { ShowWindow(*h, SW_MINIMIZE) };
        pause(300);
    }
    for h in &all {
        info(&describe(*h));
        unsafe { SwitchToThisWindow(*h, true) };
        pause(900);
        if *h != all[4] {
            let _ = unsafe { ShowWindow(*h, SW_MINIMIZE) };
            pause(400);
        }
    }
    mouse_to(960, 1000);
    for (i, scene) in ["aurore", "verre", "soie"].into_iter().enumerate() {
        shared.config.lock().choose(None, Some(Choice::Scene(scene.into())));
        desk.show();
        pause(6500);
        open();
        is("montré=100");
        picture(&format!("7{i}-vitrine-{scene}"));
        tap(VK_TAB);
        pause(600);
        picture(&format!("7{i}-vitrine-{scene}-suivante"));
        tap(VK_ESCAPE);
        release();
        pause(400);
    }
    check(true, "photos prises");
    Ok(())
}

/// Dès qu'il ne répond plus, Windows reprend la main.
fn rescue(shared: &Arc<Shared>, desk: &Desk) -> Result<()> {
    let [a, b, _c] = papers();
    let freeze = |ms: usize| {
        let _ = unsafe { PostMessageW(Some(panel()), FREEZE, WPARAM(ms), LPARAM(0)) };
    };
    println!("--- figé");
    freeze(2600);
    pause(60);
    down(VK_LMENU);
    let t = Instant::now();
    tap(VK_TAB);
    let seen = soon(2000, || theirs().is_some()).map(|_| t.elapsed().as_millis());
    let mine = ours();
    photo("99-fige-celui-de-windows");
    tap(VK_ESCAPE);
    up(VK_LMENU);
    check(seen.is_some_and(|t| t < 900) && !mine, &format!("à peine figé, celui de Windows s'ouvre en {seen:?} ms, Alt toujours tenu"));
    pause(500);
    theirs_too("figé depuis longtemps");
    pause(2200);
    let t = open();
    release();
    check(t.is_some(), "réveillé, il répond de nouveau");
    a.come();
    b.come();
    freeze(1800);
    pause(60);
    keys("alt+tab");
    let t = soon(1500, || a.is_front());
    check(t.is_some(), &format!("figé, un appui bref change quand même de fenêtre, en {t:?} ms"));
    pause(2200);

    println!("--- tombé sur une erreur");
    FALL.store(true, Ordering::Relaxed);
    let _ = unsafe { PostMessageW(Some(panel()), WM_NULL, WPARAM(0), LPARAM(0)) };
    pause(350);
    theirs_too("tombé");
    let t = ready();
    let up_ = open();
    release();
    check(t.is_some() && up_.is_some(), &format!("il se relève seul, en {t:?}"));

    println!("--- l'interrupteur");
    let turn = |on: bool| {
        shared.config.lock().tab = on;
        desk.dress();
        pause(400);
    };
    turn(false);
    theirs_too("éteint dans les réglages");
    turn(true);
    let t = ready();
    let up_ = open();
    release();
    check(t.is_some() && up_.is_some(), "rallumé, le nôtre revient");
    // Allumé et éteint bien des fois : rien ne reste derrière.
    let handles = || {
        let mut n = 0;
        let _ = unsafe { windows::Win32::System::Threading::GetProcessHandleCount(GetCurrentProcess(), &mut n) };
        n
    };
    (0..3).for_each(|_| (turn(false), turn(true)).0);
    ready();
    let n = handles();
    (0..6).for_each(|_| (turn(false), turn(true)).0);
    ready();
    check(handles() < n + 60, &format!("allumé et éteint six fois : {n} poignées, puis {}", handles()));
    // Mémoire à lui, en Mo.
    let weight = || {
        let what = format!("[int]((Get-Process -Id {}).PrivateMemorySize64 / 1MB)", std::process::id());
        let done = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &what]).output();
        done.ok().and_then(|o| String::from_utf8_lossy(&o.stdout).trim().parse::<i64>().ok()).unwrap_or_default()
    };
    // Les premières fois, il prépare ce qui resservira.
    (0..6).for_each(|_| {
        keys("alt+tab");
        open();
        release();
    });
    // Et les images prêtées par Windows.
    let lent = || unsafe { windows::Win32::System::Threading::GetGuiResources(GetCurrentProcess(), windows::Win32::System::Threading::GR_GDIOBJECTS) };
    let (before, had) = (weight(), lent());
    for i in 0..150 {
        keys("alt+tab");
        if i % 15 == 0 {
            open();
            release();
        }
    }
    pause(900);
    let (m, after, has) = (handles(), weight(), lent());
    check(m < n + 90 && before > 0 && after < before + 25 && has < had + 20, &format!("utilisé cent soixante fois : {m} poignées, {before} Mo puis {after}, {had} images puis {has}"));
    Ok(())
}
/// Une fois GlassDesk fermé, puis planté.
fn after() -> Result<()> {
    let [_a, _b, _c] = papers();
    theirs_too("GlassDesk fermé");
    let mut p = std::process::Command::new(std::env::current_exe()?).arg("--essai-menu-seul").stdout(std::process::Stdio::null()).spawn()?;
    let t = until(25, || !panel().is_invalid());
    pause(4000);
    let up_ = open();
    // Arrêté net, panneau ouvert et Alt tenu : le pire moment.
    let _ = p.kill();
    let _ = p.wait();
    pause(700);
    up(VK_LMENU);
    pause(500);
    check(t.is_some() && up_.is_some() && !ours(), &format!("un autre GlassDesk, prêt en {t:?}, arrêté net panneau ouvert"));
    theirs_too("GlassDesk planté");
    Ok(())
}

/// Par-dessus de vrais jeux.
fn over_games() -> Result<()> {
    let [a, _b, _c] = papers();
    mouse_to(500, 400);
    for kind in [Kind::Borderless, Kind::Above, Kind::Exclusive] {
        println!("--- un jeu : {kind:?}");
        a.come();
        let g = Game::start(kind)?;
        check(soon(3000, || g.is_front()).is_some(), "le jeu est devant");
        pause(1200);
        g.news();
        let before = g.pace();
        let t = open();
        let whole = is("montré=100");
        pause(400);
        photo(&format!("9{}-jeu-{}", 4 + kind as usize, format!("{kind:?}").to_lowercase()));
        let free = mouse_is_free();
        check(t.is_some() && whole && free && chosen("Alpha"), &format!("par-dessus le jeu, ouvert en {t:?} ms, la souris libre : {free}"));
        tap(VK_ESCAPE);
        up(VK_LMENU);
        let t = soon(2500, || g.is_front() && !ours());
        pause(1500);
        let after = g.pace();
        let heard = g.news();
        check(t.is_some() && after * 2 >= before, &format!("Échap rend la main au jeu en {t:?} ms : {before} puis {after} images par seconde ({heard:?})"));
        check(!heard.iter().any(|t| t == "touche 0x9" || t == "touche 0x1b"), "le jeu n'a vu ni Tab ni Échap");
        keys("alt+tab");
        let t = soon(2500, || a.is_front());
        check(t.is_some(), &format!("un appui bref le quitte en {t:?} ms : {}", describe(front())));
        pause(700);
        keys("alt+tab");
        let t = soon(3000, || g.is_front());
        check(t.is_some(), &format!("un autre y revient en {t:?} ms : {}", describe(front())));
        pause(700);
        drop(g);
        pause(1500);
    }
    Ok(())
}

/// Les droits du programme à qui est cette fenêtre : 0x2000 pour tout le monde, 0x3000 pour un administrateur.
fn rights(h: HWND) -> u32 {
    use windows::Win32::Security::*;
    use windows::Win32::System::Threading::*;
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0 };
        let (mut token, mut b, mut n) = (HANDLE::default(), [0u8; 256], 0);
        let ok = OpenProcessToken(p, TOKEN_QUERY, &mut token).is_ok() && GetTokenInformation(token, TokenIntegrityLevel, Some(b.as_mut_ptr() as *mut _), 256, &mut n).is_ok();
        let r = if ok {
            let sid = (*(b.as_ptr() as *const TOKEN_MANDATORY_LABEL)).Label.Sid;
            *GetSidSubAuthority(sid, *GetSidSubAuthorityCount(sid) as u32 - 1)
        } else {
            0
        };
        let _ = CloseHandle(token);
        let _ = CloseHandle(p);
        r
    }
}
/// Lance un programme avec les droits de tout le monde : ici, tout est lancé en administrateur.
fn low(what: &str) -> Result<()> {
    use windows::core::PWSTR;
    use windows::Win32::Security::*;
    use windows::Win32::System::Threading::*;
    unsafe {
        let (mut mine, mut less, mut sid) = (HANDLE::default(), HANDLE::default(), PSID::default());
        OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &mut mine)?;
        DuplicateTokenEx(mine, TOKEN_ALL_ACCESS, None, SecurityImpersonation, TokenPrimary, &mut less)?;
        AllocateAndInitializeSid(&SECURITY_MANDATORY_LABEL_AUTHORITY, 1, 0x2000, 0, 0, 0, 0, 0, 0, 0, &mut sid)?;
        let label = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0x20 } };
        SetTokenInformation(less, TokenIntegrityLevel, &label as *const _ as *const _, std::mem::size_of_val(&label) as u32 + GetLengthSid(sid))?;
        let (mut line, start, mut made) = (win::wide(what), STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() }, PROCESS_INFORMATION::default());
        CreateProcessAsUserW(Some(less), None, Some(PWSTR(line.as_mut_ptr())), None, None, false, CREATE_NEW_CONSOLE, None, None, &start, &mut made)?;
        for h in [mine, less, made.hProcess, made.hThread] {
            let _ = CloseHandle(h);
        }
        FreeSid(sid);
    }
    Ok(())
}
/// GlassDesk sans droits particuliers, comme chez tout le monde, face à des fenêtres lancées en administrateur.
fn modest() -> Result<()> {
    tidy();
    low(&format!("{} --essai-menu-seul", std::env::current_exe()?.display()))?;
    let t = until(30, || !panel().is_invalid());
    pause(5000);
    let [a, b, _c] = papers();
    let mine = rights(a.window());
    check(t.is_some() && rights(panel()) == 0x2000 && mine >= 0x3000, &format!("GlassDesk en {t:?}, avec les droits de tout le monde : {:#x}, face à {mine:#x}", rights(panel())));
    // Windows lui cache les touches tapées dans une fenêtre d'administrateur : c'est donc le sien qui s'ouvre.
    b.come();
    theirs_too("depuis une fenêtre d'administrateur");
    low("notepad.exe")?;
    let plain = || crate::win::ouvertes::all().into_iter().find(|h| describe(*h).to_lowercase().starts_with("notepad.exe"));
    until(12, || plain().is_some());
    pause(2500);
    let Some(n) = plain() else { return Err(anyhow::anyhow!("le bloc-notes ne s'est pas ouvert")) };
    let come = || {
        unsafe { SwitchToThisWindow(n, true) };
        soon(1500, || front() == n);
        pause(500);
    };
    come();
    info(&format!("devant : {}, droits {:#x}", describe(front()), rights(front())));
    let t = open();
    pause(1200);
    photo("89-droits-ordinaires");
    let ours_up = ours();
    release();
    check(t.is_some() && ours_up && soon(1500, || b.is_front()).is_some(), &format!("depuis une fenêtre ordinaire, le nôtre, en {t:?} ms, et il va dans une fenêtre d'administrateur : {}", describe(front())));
    // Réduite, elle aussi.
    unsafe {
        let _ = ShowWindow(b.window(), SW_MINIMIZE);
    }
    pause(600);
    b.come();
    unsafe {
        let _ = ShowWindow(b.window(), SW_MINIMIZE);
    }
    pause(700);
    come();
    let up_ = open();
    pause(900);
    release();
    let back = soon(2000, || b.is_front() && !unsafe { IsIconic(b.window()) }.as_bool());
    check(up_.is_some() && back.is_some(), &format!("et même réduite, elle revient : {back:?} ms, devant {}", describe(front())));
    kill(&["notepad.exe"]);
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(panel(), Some(&mut pid)) };
    let _ = std::process::Command::new("taskkill").args(["/F", "/PID", &pid.to_string()]).output();
    Ok(())
}

/// Deux écrans : il s'ouvre sur celui où est la souris.
pub fn two(shared: &Shared, desk: &Desk, screens: &[(String, [f32; 4])]) {
    shared.config.lock().tab = true;
    desk.dress();
    ready();
    let [_a, _b, _c] = papers();
    for (i, (name, at)) in screens.iter().enumerate() {
        let [x, y, w, h] = at.map(|v| v as i32);
        unsafe {
            let _ = SetCursorPos(x + w / 2, y + h / 3);
        }
        pause(300);
        open();
        let whole = is("montré=100");
        pause(500);
        photo(&format!("4{i}-alt-tab-ecran-{}", i + 1));
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(panel(), &mut r);
        }
        let middle = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        tap(VK_ESCAPE);
        release();
        check(whole && (middle.0 - x - w / 2).abs() < 4 && (middle.1 - y - h / 2).abs() < 4, &format!("souris sur « {name} » : Alt + Tab s'y ouvre, au milieu {middle:?}"));
    }
}

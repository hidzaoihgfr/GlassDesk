//! Le menu Démarrer : de vraies touches, de vrais clics, et celui de Windows qui doit rester à sa place.
use super::musique::Fake;
use super::*;
use crate::menu::{AROUND, GAP, SIZE};
use crate::win::menu::{stock, FALL, FREEZE, SEEN};
use crate::win::touche::WATCHING;
use windows::core::BOOL;
use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::{AppVisibility, IAppVisibility};

pub(super) fn soon(ms: u64, mut ok: impl FnMut() -> bool) -> Option<u128> {
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(ms) {
        if ok() {
            return Some(t.elapsed().as_millis());
        }
        pause(8);
    }
    None
}
pub(super) fn info(t: &str) {
    println!("        {t}");
}

// ---------------- Les fenêtres ----------------

fn program(pid: u32) -> String {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return "?".into() };
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        if ok { win::text(&b[..n as usize]).rsplit('\\').next().unwrap_or("?").to_string() } else { "?".into() }
    }
}
pub(super) fn describe(h: HWND) -> String {
    if h.is_invalid() {
        return "rien".into();
    }
    let (mut pid, mut c, mut t) = (0, [0u16; 128], [0u16; 128]);
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        GetClassNameW(h, &mut c);
        GetWindowTextW(h, &mut t);
    }
    format!("{} / {} / {}", program(pid), win::text(&c), win::text(&t))
}
pub(super) fn front() -> HWND {
    unsafe { GetForegroundWindow() }
}
/// Les fenêtres vraiment affichées, et leur description.
pub(super) fn shown() -> Vec<String> {
    visible().into_iter().map(describe).collect()
}
pub(super) fn visible() -> Vec<HWND> {
    unsafe extern "system" fn one(h: HWND, to: LPARAM) -> BOOL {
        let mut hidden = 0u32;
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as *mut _, 4);
        if IsWindowVisible(h).as_bool() && hidden == 0 {
            (*(to.0 as *mut Vec<HWND>)).push(h);
        }
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(one), LPARAM(&mut v as *mut _ as isize));
    }
    v
}
/// Le menu de Windows est-il ouvert ?
pub(super) fn theirs() -> bool {
    let says = unsafe { CoCreateInstance::<_, IAppVisibility>(&AppVisibility, None, CLSCTX_ALL).and_then(|a| a.IsLauncherVisible()) }.is_ok_and(|b| b.as_bool());
    says || shown().iter().any(|s| s.starts_with("StartMenuExperienceHost.exe") || s.starts_with("SearchHost.exe"))
}
pub(super) fn window() -> HWND {
    unsafe { FindWindowW(w!("GlassDeskMenu"), None) }.unwrap_or_default()
}
/// Le nôtre est-il affiché, et devant ?
pub(super) fn ours() -> bool {
    let h = window();
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
        // Toute petite, elle n'est pas encore à sa place.
        !h.is_invalid() && IsWindowVisible(h).as_bool() && r.right - r.left > 100 && front() == h
    }
}
fn state() -> String {
    SEEN.lock().0.clone()
}
/// Attend que le menu en soit là. Ces machines n'affichent que quelques images par seconde.
pub(super) fn is(what: &str) -> bool {
    soon(3500, || state().contains(what)).is_some()
}
/// Le temps que l'écran montre la dernière image, puis une photo.
pub(super) fn picture(name: &str) {
    pause(520);
    photo(name);
}
/// Le milieu du bouton Démarrer, là où il est en ce moment.
pub(super) fn start_button() -> Option<(i32, i32)> {
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::*;
    unsafe {
        let a: IUIAutomation = CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL).ok()?;
        let bar = a.ElementFromHandle(FindWindowW(w!("Shell_TrayWnd"), None).ok()?).ok()?;
        let c = a.CreatePropertyCondition(UIA_AutomationIdPropertyId, &VARIANT::from("StartButton")).ok()?;
        let r = bar.FindFirst(TreeScope_Descendants, &c).ok()?.CurrentBoundingRectangle().ok()?;
        (r.right > r.left).then_some(((r.left + r.right) / 2, (r.top + r.bottom) / 2))
    }
}

// ---------------- Les gestes ----------------

pub(super) fn send(i: INPUT) {
    unsafe { SendInput(&[i], std::mem::size_of::<INPUT>() as i32) };
}
pub(super) fn key(vk: VIRTUAL_KEY, up: bool) {
    let mut f = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if matches!(vk, VK_LWIN | VK_RWIN | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    send(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: f, ..Default::default() } } });
}
/// « win », « win+maj+s », « esc »…
pub(super) fn keys(s: &str) {
    let all: Vec<VIRTUAL_KEY> = s.split('+').map(|k| match k {
        "win" => VK_LWIN,
        "maj" => VK_SHIFT,
        "ctrl" => VK_CONTROL,
        "alt" => VK_LMENU,
        "esc" => VK_ESCAPE,
        "entrée" => VK_RETURN,
        "tab" => VK_TAB,
        "bas" => VK_DOWN,
        "haut" => VK_UP,
        "gauche" => VK_LEFT,
        "droite" => VK_RIGHT,
        "retour" => VK_BACK,
        k => VIRTUAL_KEY(k.to_uppercase().bytes().next().unwrap_or(b'A') as u16),
    }).collect();
    all.iter().for_each(|k| {
        key(*k, false);
        pause(18);
    });
    all.iter().rev().for_each(|k| {
        key(*k, true);
        pause(18);
    });
}
pub(super) fn write(t: &str) {
    for c in t.bytes() {
        let k = if c == b' ' { VK_SPACE } else { VIRTUAL_KEY(c.to_ascii_uppercase() as u16) };
        key(k, false);
        pause(9);
        key(k, true);
        pause(9);
    }
}
pub(super) fn mouse_to(x: i32, y: i32) {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let to = |v: i32, m: i32| (v * 65536 + 32768) / m;
    send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: to(x, w), dy: to(y, h), dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, ..Default::default() } } });
}
pub(super) fn button(f: MOUSE_EVENT_FLAGS, data: i32) {
    send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: f, mouseData: data as u32, ..Default::default() } } });
}
pub(super) fn go(x: i32, y: i32) {
    for k in [18, 7, 2, 0] {
        mouse_to(x + k, y);
        pause(20);
    }
    pause(110);
}
pub(super) fn click(x: i32, y: i32, right: bool) {
    go(x, y);
    button(if right { MOUSEEVENTF_RIGHTDOWN } else { MOUSEEVENTF_LEFTDOWN }, 0);
    pause(50);
    button(if right { MOUSEEVENTF_RIGHTUP } else { MOUSEEVENTF_LEFTUP }, 0);
    pause(60);
}
/// Un endroit du panneau, en points, tel qu'il est à l'écran.
pub(super) fn at(x: f32, y: f32) -> (i32, i32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(window(), &mut r);
    }
    // Le menu est au-dessus de la barre : sa marge du bas est fixe, et l'échelle s'en déduit.
    let k = (r.right - r.left) as f32 / (SIZE.x + 2.0 * AROUND);
    let top = r.bottom as f32 - (GAP + SIZE.y) * k;
    (r.left + ((AROUND + x) * k) as i32, (top + y * k) as i32)
}
pub(super) fn press(x: f32, y: f32, right: bool) {
    let (x, y) = at(x, y);
    // Jamais ailleurs que sur notre menu : à la même place, celui de Windows a son vrai bouton pour éteindre.
    let on = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
    if on != window() {
        return info(&format!("pas de clic en {x}, {y} : ce n'est pas notre menu, c'est {}", describe(on)));
    }
    click(x, y, right);
}
/// Windows n'attend pas : aucune touche ne doit être retenue longtemps, même sur un PC à fond.
pub(super) fn prompt() {
    let most = crate::win::clavier::TRACE.lock().1;
    check(most < 200, &format!("aucune touche n'attend GlassDesk : {most} ms au plus"));
}
/// Le menu ne s'est pas ouvert comme prévu : tout ce qui aide à comprendre.
fn why(name: &str) {
    info(&format!("devant : {} ; celui de Windows ouvert : {}, le nôtre : {}, prêt : {}", describe(front()), theirs(), ours(), crate::win::touche::LINE.ready.load(Ordering::Relaxed)));
    info(&format!("à l'écran : {}", shown().join(" | ")));
    crate::win::clavier::TRACE.lock().0.iter().rev().take(24).rev().for_each(|t| println!("          . {t}"));
    photo(name);
}
/// Le milieu d'une épinglée.
fn pin(i: usize) -> (f32, f32) {
    (20.0 + 100.0 * (i % 6) as f32 + 50.0, 124.0 + 91.0 * (i / 6) as f32 + 36.0)
}

/// Ferme ce qui traîne : le menu de Windows, puis le nôtre.
pub(super) fn tidy() {
    for _ in 0..3 {
        if !theirs() && !ours() {
            break;
        }
        keys("esc");
        pause(420);
    }
}
pub(super) fn open() -> bool {
    keys("win");
    soon(1500, ours).is_some() && is("montré=100")
}
pub(super) fn kill(names: &[&str]) {
    let mut c = std::process::Command::new("taskkill");
    c.arg("/F").args(names.iter().flat_map(|n| ["/IM", n]));
    let _ = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
}

pub(super) fn settings(look: Look, menu: bool) -> Arc<Shared> {
    let shared = Arc::new(Shared { config: parking_lot::Mutex::new(Config::load()), ..Default::default() });
    let mut c = shared.config.lock();
    (c.look, c.menu) = (look, menu);
    // Le parcours des disques a ses propres essais : ailleurs, il fausserait ce que coûte tout le reste.
    c.find = false;
    drop(c);
    shared
}

/// Ce lecteur joue ce morceau : quand le menu le montre-t-il, avec sa pochette ?
fn heard(f: &Fake, title: &str, artist: &str, ink: [u8; 3], ms: u64) -> Option<u128> {
    let there = || stock().song.is_some_and(|s| s.title == title && s.playing && s.cover.is_some());
    f.play(title, artist, ink).ok()?;
    let t = soon(ms, there);
    let known = Fake::known();
    info(&format!("« {title} » : menu {:?} en {t:?} ms ; Windows {known:?} ; {}", stock().song.map(|s| (s.title, s.playing, s.cover.is_some())), crate::win::musique::said()));
    // Windows perd parfois lui-même un morceau, ou sa pochette. GlassDesk n'y peut rien : le lecteur le redit.
    if t.is_some() || known.iter().any(|k| k.1 == title && k.2 && k.3) {
        return t;
    }
    f.play(title, artist, ink).ok()?;
    let t = soon(ms, there);
    info(&format!("redit : en {t:?} ms ; Windows {:?}", Fake::known()));
    t
}

/// Le service de Windows qui connaît les lecteurs : arrêté, puis relancé ou non. Windows le relance de lui-même quand on en a besoin.
fn stop_players(again: bool) {
    let what = format!("Get-Service NPSMSvc_* | ForEach-Object {{ {}-Service $_.Name -Force; (Get-Service $_.Name).Status }}", if again { "Restart" } else { "Stop" });
    let done = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &what]).output();
    info(&format!("service de musique : {}", done.map(|o| format!("{} {}", String::from_utf8_lossy(&o.stdout).trim(), String::from_utf8_lossy(&o.stderr).trim())).unwrap_or_else(|e| e.to_string())));
}

/// Un lecteur, et rien d'autre : le menu le voit-il, même quand le service de Windows vient de démarrer, ou redémarre ?
/// `late` : l'attente, en millisecondes, entre GlassDesk et le lecteur. `how` : « sta » pour un lecteur d'un seul fil, « arret » pour un
/// service arrêté au départ.
pub fn player(late: u64, how: &str) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, if how.contains("sta") { COINIT_APARTMENTTHREADED } else { COINIT_MULTITHREADED }) };
    stop_players(!how.contains("arret"));
    let desk = Desk::start(settings(Look::Island, true));
    pause(late);
    if late > 1000 {
        info("relancé sans aucun lecteur");
        stop_players(true);
    }
    let f = Fake::new()?;
    let t = heard(&f, "Nightcall", "Kavinsky", [226, 104, 32], 14000);
    check(t.is_some(), &format!("la musique arrive dans le menu en {t:?} ms"));
    stop_players(true);
    let t = heard(&f, "Resonance", "Home", [40, 90, 200], 14000);
    check(t.is_some(), &format!("le service de Windows relancé, elle revient en {t:?} ms"));
    let t = heard(&f, "Midnight City", "M83", [150, 40, 160], 4000);
    check(t.is_some(), &format!("et suit de nouveau les morceaux en {t:?} ms"));
    desk.close();
    Ok(())
}

/// Des lecteurs qui se mettent à jouer juste après s'être présentés, un peu plus tard à chaque fois : GlassDesk en manque-t-il ?
pub fn starts() -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let desk = Desk::start(settings(Look::Island, true));
    pause(1500);
    let (mut missed, mut late, mut worst, mut slow) = (0, 0, 0, vec![]);
    for i in 0..50u64 {
        let gap = i * 4 % 160;
        let title = format!("Départ {i}");
        let f = Fake::new()?;
        pause(gap);
        f.begin(&title)?;
        let t = soon(4000, || stock().song.is_some_and(|s| s.title == title && s.playing));
        match t {
            None => {
                missed += 1;
                info(&format!("{title}, {gap} ms après : manqué ; Windows {:?} ; {}", Fake::known(), crate::win::musique::said()));
            }
            Some(t) => {
                worst = worst.max(t);
                if t > 400 {
                    late += 1;
                    slow.push((gap, t));
                }
            }
        }
        f.quit();
        soon(3000, || stock().song.is_none());
    }
    info(&format!("rattrapés, attente puis délai en ms : {slow:?} ; {}", crate::win::musique::said()));
    check(missed == 0, &format!("50 départs : {missed} manqués, {late} rattrapés, le plus long en {worst} ms"));
    // Rien ne joue : la liste ne doit pas être redemandée sans cesse.
    let n = crate::win::musique::RENEWED.load(Ordering::Relaxed);
    pause(21_000);
    let n = crate::win::musique::RENEWED.load(Ordering::Relaxed) - n;
    check(n <= 3, &format!("sans musique, {n} listes neuves en 21 secondes"));
    desk.close();
    Ok(())
}

/// Suivre la musique toute la journée : qu'est-ce que cela coûte, et la mémoire tient-elle ?
pub fn wear() -> Result<()> {
    use windows::Foundation::TypedEventHandler;
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
    let _ = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // Mémoire en Ko, poignées, calcul en ms : Windows les donne lui-même.
    let weigh = || -> Result<[f64; 3]> {
        let what = format!("$p = Get-Process -Id {}; \"$([int]($p.PrivateMemorySize64 / 1KB)) $($p.HandleCount) $([int]$p.TotalProcessorTime.TotalMilliseconds)\"", std::process::id());
        let done = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &what]).output()?;
        let v: Vec<f64> = String::from_utf8_lossy(&done.stdout).split_whitespace().filter_map(|n| n.parse().ok()).collect();
        v.try_into().map_err(|v| anyhow::anyhow!("mesure : {v:?}"))
    };
    let list = || -> Result<()> {
        let m = Manager::RequestAsync()?.join()?;
        let a = m.SessionsChanged(&TypedEventHandler::new(|_, _| Ok(())))?;
        let _ = m.GetSessions()?.Size()?;
        Ok(m.RemoveSessionsChanged(a)?)
    };
    let measure = |what: &str, n: u32, each: &dyn Fn() -> Result<()>| -> Result<()> {
        (0..n / 5).try_for_each(|_| each())?;
        let (a, t) = (weigh()?, Instant::now());
        (0..n).try_for_each(|_| each())?;
        let (spent, b) = (t.elapsed(), weigh()?);
        let d = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
        check(d[0] < 4096.0 && d[1] < 100.0, &format!("{what}, {n} fois en {spent:.1?} : {:.2} ms de calcul chacune, {} Ko et {} poignées de plus", d[2] / n as f64, d[0], d[1]));
        Ok(())
    };
    measure("liste neuve", 2000, &list)?;
    let f = Fake::new()?;
    f.play("Nightcall", "Kavinsky", [226, 104, 32])?;
    pause(500);
    let s = Manager::RequestAsync()?.join()?.GetCurrentSession()?;
    measure("lecture du morceau", 2000, &|| {
        let p = s.TryGetMediaPropertiesAsync()?.join()?;
        let _ = (p.Title()?, s.GetPlaybackInfo()?.PlaybackStatus()?, s.GetTimelineProperties()?.EndTime()?);
        Ok(())
    })?;
    measure("ouverture de la pochette", 500, &|| {
        let from = s.TryGetMediaPropertiesAsync()?.join()?.Thumbnail()?.OpenReadAsync()?.join()?;
        anyhow::ensure!(from.Size()? > 0);
        Ok(())
    })
}

/// Un GlassDesk à part, qu'on pourra arrêter brutalement.
pub fn alone() -> Result<()> {
    let _desk = Desk::start(settings(Look::Island, true));
    pause(120_000);
    Ok(())
}

/// Agrandit tout, comme dans les paramètres de Windows : 0 pour 100 %, 1 pour 125 %, 2 pour 150 %.
pub(super) fn zoom(step: i32) -> bool {
    use windows::Win32::Devices::Display::*;
    #[repr(C)]
    struct Get {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        least: i32,
        now: i32,
        most: i32,
    }
    #[repr(C)]
    struct Set {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        to: i32,
    }
    unsafe {
        let (mut n, mut m) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut m).is_err() {
            return false;
        }
        let (mut paths, mut modes) = (vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize]);
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut n, paths.as_mut_ptr(), &mut m, modes.as_mut_ptr(), None).is_err() || n == 0 {
            return false;
        }
        let s = paths[0].sourceInfo;
        // Ces deux demandes ne sont pas dans la documentation : ce sont celles des paramètres de Windows.
        let head = |kind, size| DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind), size, adapterId: s.adapterId, id: s.id };
        let mut g = Get { header: head(-3, 32), least: 0, now: 0, most: 0 };
        if DisplayConfigGetDeviceInfo(&mut g.header) != 0 {
            return false;
        }
        let to = Set { header: head(-4, 24), to: g.least + step };
        let ok = DisplayConfigSetDeviceInfo(&to.header) == 0;
        info(&format!("agrandissement de {} à {} : {ok}", g.now - g.least, step));
        pause(3500);
        ok
    }
}

/// Une fenêtre qui couvre tout l'écran, comme un jeu.
fn full() -> isize {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    fake(WS_EX_TOPMOST, WS_POPUP, w, h)
}
/// Une fenêtre ordinaire, qui ne couvre pas la barre.
pub(super) fn plain_window() -> isize {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let r = fake(WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW, w - 40, h - 90);
    pause(600);
    r
}
fn fake(ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, w: i32, h: i32) -> isize {
    unsafe extern "system" fn on(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        DefWindowProcW(h, m, w, l)
    }
    let (ok, made) = channel();
    std::thread::spawn(move || unsafe {
        let me = GetModuleHandleW(None).unwrap_or_default();
        let c = WNDCLASSW { lpfnWndProc: Some(on), hInstance: me.into(), lpszClassName: w!("GlassDeskJeu"), hbrBackground: HBRUSH(GetStockObject(DKGRAY_BRUSH).0), ..Default::default() };
        RegisterClassW(&c);
        let h = CreateWindowExW(ex, w!("GlassDeskJeu"), w!("Fenêtre d'essai"), style | WS_VISIBLE, 0, 0, w, h, None, None, Some(me.into()), None).unwrap_or_default();
        send(INPUT { r#type: INPUT_MOUSE, ..Default::default() });
        let _ = SetForegroundWindow(h);
        let _ = ok.send(h.0 as isize);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
    made.recv().unwrap_or_default()
}

/// Un jeu : il dessine sans arrêt avec la carte graphique, sans bord, enferme et cache la souris, et la relâche quand il perd la main.
pub(super) struct Game {
    window: isize,
    /// Les images montrées, les touches et les clics reçus, et s'il est devant.
    images: Arc<AtomicU32>,
    heard: Arc<parking_lot::Mutex<Vec<String>>>,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Kind {
    /// Sans bord, comme Roblox et la plupart des jeux d'aujourd'hui.
    Borderless,
    /// Pareil, et toujours au-dessus des autres fenêtres.
    Above,
    /// À l'ancienne : il change la taille de l'écran, la rend quand il perd la main, et se réduit.
    Exclusive,
}
impl Game {
    pub fn start(kind: Kind) -> Result<Game> {
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        Game::on(kind, [0, 0, w, h])
    }
    /// Sur un autre écran.
    pub fn on(kind: Kind, [x, y, w, h]: [i32; 4]) -> Result<Game> {
        use windows::Win32::Graphics::Direct3D::*;
        use windows::Win32::Graphics::Direct3D11::*;
        use windows::Win32::Graphics::Dxgi::{Common::*, *};
        thread_local!(static HEARD: std::cell::RefCell<(Arc<parking_lot::Mutex<Vec<String>>>, bool)> = Default::default());
        unsafe extern "system" fn on(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
            let say = |t: String| HEARD.with(|s| s.borrow().0.lock().push(t));
            match m {
                WM_ACTIVATE => {
                    let on = w.0 as u32 & 0xffff != WA_INACTIVE;
                    say(if on { "devant" } else { "derrière" }.into());
                    if HEARD.with(|s| s.borrow().1) {
                        if on {
                            let small = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, dmPelsWidth: 800, dmPelsHeight: 600, dmFields: DM_PELSWIDTH | DM_PELSHEIGHT, ..Default::default() };
                            ChangeDisplaySettingsExW(None, Some(&small), None, CDS_FULLSCREEN, None);
                            let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 800, 600, SWP_NOACTIVATE);
                        } else {
                            let _ = ShowWindow(h, SW_MINIMIZE);
                            ChangeDisplaySettingsExW(None, None, None, CDS_TYPE(0), None);
                        }
                    }
                    if on {
                        let mut r = RECT::default();
                        let _ = GetWindowRect(h, &mut r);
                        // Enfermée un peu à l'écart des bords : on verra si elle en sort.
                        let _ = InflateRect(&mut r, -40, -60);
                        let _ = ClipCursor(Some(&r));
                    } else {
                        let _ = ClipCursor(None);
                    }
                    ShowCursor(!on);
                    return LRESULT(0);
                }
                WM_KEYDOWN | WM_SYSKEYDOWN => say(format!("touche {:#x}", w.0)),
                WM_LBUTTONDOWN => say("clic".into()),
                WM_CLOSE => {
                    let _ = DestroyWindow(h);
                    PostQuitMessage(0);
                    return LRESULT(0);
                }
                _ => {}
            }
            DefWindowProcW(h, m, w, l)
        }
        let (images, heard) = (Arc::new(AtomicU32::new(0)), Arc::new(parking_lot::Mutex::new(vec![])));
        let (n, log) = (images.clone(), heard.clone());
        let (ok, made) = channel();
        std::thread::spawn(move || unsafe {
            HEARD.with(|s| *s.borrow_mut() = (log, kind == Kind::Exclusive));
            let me = GetModuleHandleW(None).unwrap_or_default();
            RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on), hInstance: me.into(), lpszClassName: w!("GlassDeskVraiJeu"), ..Default::default() });
            let ex = if kind == Kind::Borderless { WINDOW_EX_STYLE(0) } else { WS_EX_TOPMOST };
            let window = CreateWindowExW(ex, w!("GlassDeskVraiJeu"), w!("Un jeu"), WS_POPUP | WS_VISIBLE, x, y, w, h, None, None, Some(me.into()), None).unwrap_or_default();
            let draw = || -> Result<(ID3D11DeviceContext, IDXGISwapChain1, ID3D11RenderTargetView)> {
                let (mut d, mut c) = (None, None);
                let mut make = |kind| D3D11CreateDevice(None, kind, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d), None, Some(&mut c));
                make(D3D_DRIVER_TYPE_HARDWARE).or_else(|_| make(D3D_DRIVER_TYPE_WARP))?;
                let (d, c) = (d.context("carte")?, c.context("carte")?);
                let from: IDXGIFactory2 = windows::core::Interface::cast::<IDXGIDevice>(&d)?.GetAdapter()?.GetParent()?;
                let what = DXGI_SWAP_CHAIN_DESC1 { Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, ..Default::default() };
                let s = from.CreateSwapChainForHwnd(&d, window, &what, None, None)?;
                let mut v = None;
                d.CreateRenderTargetView(&s.GetBuffer::<ID3D11Texture2D>(0)?, None, Some(&mut v))?;
                Ok((c, s, v.context("vue")?))
            }();
            send(INPUT { r#type: INPUT_MOUSE, ..Default::default() });
            let _ = SetForegroundWindow(window);
            let _ = ok.send((window.0 as isize, draw.as_ref().err().map(|e| e.to_string())));
            let (mut m, born) = (MSG::default(), Instant::now());
            loop {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    if m.message == WM_QUIT {
                        if kind == Kind::Exclusive {
                            ChangeDisplaySettingsExW(None, None, None, CDS_TYPE(0), None);
                        }
                        let _ = ClipCursor(None);
                        return;
                    }
                    DispatchMessageW(&m);
                }
                match &draw {
                    Ok((c, s, v)) => {
                        // Un ciel qui change doucement : assez pour voir s'il s'arrête.
                        let t = born.elapsed().as_secs_f32();
                        c.OMSetRenderTargets(Some(&[Some(v.clone())]), None);
                        c.ClearRenderTargetView(v, &[0.16 + 0.10 * t.sin(), 0.42, 0.62 + 0.2 * (0.7 * t).cos(), 1.0]);
                        let _ = s.Present(1, DXGI_PRESENT(0)).ok();
                        n.fetch_add(1, Ordering::Relaxed);
                    }
                    Err(_) => pause(16),
                }
            }
        });
        let (window, wrong) = made.recv()?;
        if let Some(e) = wrong {
            info(&format!("ce jeu ne dessine pas : {e}"));
        }
        Ok(Game { window, images, heard })
    }
    pub fn is_front(&self) -> bool {
        front().0 as isize == self.window
    }
    /// Ce qu'il a reçu depuis la dernière fois.
    pub fn news(&self) -> Vec<String> {
        std::mem::take(&mut *self.heard.lock())
    }
    /// La même chose, une fois ceci arrivé. Ces machines sont lentes.
    pub fn news_with(&self, what: &str) -> Vec<String> {
        soon(1500, || self.heard.lock().iter().any(|t| t == what));
        pause(150);
        self.news()
    }
    /// Combien d'images par seconde en ce moment.
    pub fn pace(&self) -> u32 {
        let n = self.images.load(Ordering::Relaxed);
        pause(1000);
        self.images.load(Ordering::Relaxed) - n
    }
}
impl Drop for Game {
    fn drop(&mut self) {
        finish(self.window);
    }
}
/// La barre des tâches se voit-elle, au bas de l'écran ?
pub(super) fn bar_is_seen() -> bool {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let at = unsafe { GetAncestor(WindowFromPoint(POINT { x: w - 200, y: h - 20 }), GA_ROOT) };
    describe(at).contains("Shell_TrayWnd")
}
/// La souris est-elle libre, et visible ?
pub(super) fn mouse_is_free() -> bool {
    let (mut r, mut c) = (RECT::default(), CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() });
    unsafe {
        let _ = GetClipCursor(&mut r);
        let _ = GetCursorInfo(&mut c);
        r.right - r.left >= GetSystemMetrics(SM_CXVIRTUALSCREEN) && c.flags == CURSOR_SHOWING
    }
}

/// Par-dessus de vrais jeux : il s'ouvre, prend les touches, puis rend tout comme il l'a trouvé.
fn games(shared: &Arc<Shared>, desk: &Desk) -> Result<()> {
    // D'abord comme Windows : que devient la barre quand son menu s'ouvre par-dessus un jeu ?
    shared.config.lock().over = false;
    desk.dress();
    {
        let g = Game::start(Kind::Borderless)?;
        let t = until(4, || !WATCHING.load(Ordering::Relaxed));
        pause(800);
        let low = !bar_is_seen();
        keys("win");
        let u = soon(2500, theirs);
        check(t.is_some() && u.is_some() && !ours(), &format!("éteint, un jeu vu en {t:?} : plus rien n'est guetté, la touche ouvre celui de Windows"));
        pause(900);
        info(&format!("avec celui de Windows : barre cachée avant {low}, vue pendant {}", bar_is_seen()));
        photo("80-jeu-et-menu-de-windows");
        tidy();
        pause(900);
        info(&format!("refermé : barre vue {}, jeu devant {}", bar_is_seen(), g.is_front()));
    }
    shared.config.lock().over = true;
    desk.dress();
    pause(900);

    for kind in [Kind::Borderless, Kind::Above, Kind::Exclusive] {
        println!("--- {kind:?}");
        let g = Game::start(kind)?;
        pause(1500);
        let size = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        info(&format!("devant : {}, écran {size:?}, {} images par seconde, barre vue {}", describe(front()), g.pace(), bar_is_seen()));
        g.news();
        if kind == Kind::Exclusive {
            keys("win");
            let t = soon(3000, ours);
            // Le temps que l'écran reprenne sa taille.
            pause(2500);
            let (size, mut r) = (unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }, RECT::default());
            unsafe {
                let _ = GetWindowRect(window(), &mut r);
            }
            let middle = (r.left + r.right) / 2;
            photo("84-jeu-a-l-ancienne");
            check(t.is_some() && ours() && !theirs() && (middle - size.0 / 2).abs() < 4 && r.bottom <= size.1, &format!("l'écran rendu à sa taille {size:?}, le menu reste, au milieu : {r:?}, ouvert en {t:?} ms ; {:?}", g.news()));
            write("note");
            check(is("recherche=note"), &format!("et la recherche marche : {}", state()));
            keys("esc");
            pause(400);
            keys("esc");
            pause(700);
            check(!ours() && !theirs(), &format!("Échap le referme : devant, {}", describe(front())));
            continue;
        }
        let (mut opened, mut closed, mut back) = (0, 0, 0);
        SEEN.lock().1.clear();
        for i in 0..5 {
            keys("win");
            let up = soon(1500, ours).is_some() && is("montré=100") && !theirs();
            opened += up as u32;
            if i == 0 {
                pause(500);
                check(bar_is_seen(), "la barre des tâches est là aussi, comme avec le menu de Windows");
                // Dès qu'on la bouge.
                go(700, 400);
                photo(&format!("8{}-menu-par-dessus-{}", if kind == Kind::Above { 3 } else { 1 }, if kind == Kind::Above { "un-jeu-toujours-devant" } else { "un-jeu" }));
                check(mouse_is_free(), "la souris est libre, et se voit");
            }
            keys(if i % 2 == 0 { "win" } else { "esc" });
            closed += soon(1500, || !ours()).is_some() as u32;
            back += soon(1500, || g.is_front()).is_some() as u32;
            pause(500);
        }
        let times = SEEN.lock().1.clone();
        check(opened == 5 && closed == 5 && back == 5, &format!("par-dessus le jeu, ouvert {opened} fois sur 5, refermé {closed} fois, et le jeu revient devant {back} fois ; en {:?} ms", times.iter().map(|t| t.round()).collect::<Vec<_>>()));
        let low = soon(1500, || !bar_is_seen());
        check(low.is_some(), &format!("le jeu revenu, la barre repart derrière lui en {low:?} ms"));
        info(&format!("le jeu a vu : {:?}", g.news()));

        keys("win");
        soon(1500, ours);
        g.news();
        write("note");
        let typed = is("recherche=note");
        let n = g.news();
        check(typed && !n.iter().any(|t| t.starts_with("touche")), &format!("la recherche reçoit les touches, le jeu aucune : {} ; {n:?}", state()));
        keys("esc");
        pause(300);
        keys("esc");
        soon(1500, || g.is_front());
        keys("a");
        let n = g.news_with("touche 0x41");
        check(n.iter().any(|t| t == "touche 0x41"), &format!("et le jeu les retrouve ensuite : {n:?}"));

        keys("win");
        soon(1500, ours);
        pause(400);
        g.news();
        click(60, 200, false);
        let gone = soon(1500, || !ours()).is_some();
        let again = soon(1500, || g.is_front()).is_some();
        let n = g.news_with("clic");
        check(gone && again && n.iter().filter(|t| *t == "clic").count() == 1, &format!("un clic sur le jeu referme le menu, et le jeu le reçoit une fois : {n:?}"));
        check(g.pace() > 0 && !bar_is_seen(), "le jeu tourne toujours, sans la barre par-dessus");

        // Juste au bord, dans l'ombre du menu.
        keys("win");
        soon(1500, ours);
        pause(400);
        g.news();
        press(-14.0, 200.0, false);
        let gone = soon(1500, || !ours()).is_some();
        let again = soon(1500, || g.is_front()).is_some();
        let low = soon(1500, || !bar_is_seen());
        let n = g.news_with("clic");
        check(gone && again && low.is_some() && n.iter().filter(|t| *t == "clic").count() == 1, &format!("juste au bord aussi, et la barre repart en {low:?} ms : {n:?}"));

        // Un clic sur la barre : elle reste, jusqu'au retour dans le jeu.
        keys("win");
        soon(1500, ours);
        pause(500);
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        click(w * 3 / 4 + 4, h - 22, false);
        let gone = soon(1500, || !ours()).is_some();
        pause(1200);
        let kept = bar_is_seen();
        info(&format!("après un clic sur la barre, devant : {}", describe(front())));
        click(60, 200, false);
        let again = soon(1500, || g.is_front()).is_some();
        let low = soon(2500, || !bar_is_seen());
        // Un jeu toujours au-dessus des autres fenêtres l'est aussi de la barre.
        check(gone && (kept || kind == Kind::Above) && again && low.is_some(), &format!("un clic sur la barre la garde devant ({kept}), un clic dans le jeu la renvoie derrière en {low:?} ms"));

        // Une application lancée depuis le menu passe devant le jeu.
        if kind == Kind::Borderless {
            keys("win");
            soon(1500, ours);
            write("notepad");
            is("recherche=notepad");
            pause(300);
            keys("entrée");
            let t = until(12, || describe(front()).to_lowercase().starts_with("notepad.exe"));
            check(t.is_some(), &format!("une application lancée par-dessus le jeu s'ouvre devant en {t:?} : {}", describe(front())));
            check(bar_is_seen(), "avec la barre");
            photo("82-application-lancee");
            kill(&["notepad.exe"]);
            pause(800);
            if !g.is_front() {
                click(60, 200, false);
            }
            let low = soon(2500, || !bar_is_seen());
            check(low.is_some() && g.is_front(), &format!("elle fermée, le jeu revient, et la barre repart en {low:?} ms"));
        }
    }
    pause(1500);
    check(open(), "les jeux fermés, il s'ouvre comme d'habitude");
    tidy();

    println!("--- un jeu qui passe en fenêtre, puis GlassDesk fermé");
    let g = Game::start(Kind::Borderless)?;
    soon(3000, || g.is_front());
    pause(1000);
    let h = HWND(g.window as *mut _);
    keys("win");
    soon(1500, ours);
    pause(400);
    keys("esc");
    soon(1500, || g.is_front());
    let low = soon(1500, || !bar_is_seen());
    unsafe {
        SetWindowLongPtrW(h, GWL_STYLE, (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize);
        let _ = SetWindowPos(h, None, 60, 60, 700, 500, SWP_NOZORDER | SWP_FRAMECHANGED);
    }
    let up = soon(2500, bar_is_seen);
    pause(900);
    check(low.is_some() && up.is_some() && bar_is_seen(), &format!("le jeu mis en fenêtre, la barre est là en {up:?} ms, et y reste"));
    unsafe {
        SetWindowLongPtrW(h, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
        let _ = SetWindowPos(h, None, 0, 0, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN), SWP_NOZORDER | SWP_FRAMECHANGED);
    }
    let low = soon(2500, || !bar_is_seen());
    check(low.is_some(), &format!("de nouveau en plein écran, elle repart en {low:?} ms"));
    // Fermé alors que son menu est ouvert par-dessus le jeu.
    keys("win");
    soon(1500, ours);
    pause(500);
    desk.close();
    pause(300);
    click(60, 200, false);
    let low = soon(2500, || !bar_is_seen());
    check(g.is_front() && low.is_some(), &format!("GlassDesk fermé à ce moment-là, la barre repart aussi en {low:?} ms"));
    Ok(())
}
pub(super) fn finish(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(HWND(h as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
}

/// Avec plusieurs écrans, il s'ouvre sur celui de la souris.
pub fn follows(screens: &[(String, [f32; 4])]) {
    until(20, || WATCHING.load(Ordering::Relaxed) && !stock().apps.is_empty());
    for (i, (name, [x, y, w, h])) in screens.iter().enumerate() {
        unsafe {
            let _ = SetCursorPos((x + w / 2.0) as i32, (y + 300.0) as i32);
        }
        pause(300);
        let up = open();
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(window(), &mut r);
        }
        let inside = r.left >= *x as i32 && r.right <= (x + w) as i32 && r.top >= *y as i32 && r.bottom <= (y + h) as i32;
        check(up && inside && !theirs(), &format!("souris sur « {name} » : le menu Démarrer s'y ouvre, de {} à {}", r.left, r.right));
        photo(&format!("3{i}-menu-sur-{}", if i == 0 { "le-premier" } else { "le-deuxieme" }));
        keys("esc");
        pause(400);
    }
    // Un jeu sur le dernier écran : le menu et la barre de cet écran-là viennent par-dessus.
    if let Some((name, r)) = screens.last().filter(|_| screens.len() > 1) {
        let [x, y, w, h] = r.map(|v| v as i32);
        let Ok(g) = Game::on(Kind::Borderless, [x, y, w, h]) else { return };
        unsafe {
            let _ = SetCursorPos(x + w / 2, y + 300);
        }
        pause(1500);
        let bar = || describe(unsafe { GetAncestor(WindowFromPoint(POINT { x: x + w - 200, y: y + h - 20 }), GA_ROOT) }).contains("TrayWnd");
        let (before, up) = (bar(), open());
        pause(500);
        let during = bar();
        photo("38-jeu-sur-le-deuxieme");
        keys("esc");
        let back = soon(1500, || g.is_front()).is_some();
        pause(500);
        check(up && back && !before && during && !bar(), &format!("un jeu sur « {name} » : menu {up}, barre avant {before}, pendant {during}, après {}, jeu revenu {back}", bar()));
    }
}

/// Le nom de ces applications.
fn named(ids: &[String]) -> Vec<String> {
    ids.iter().filter_map(|id| stock().apps.iter().find(|a| a.id == *id).map(|a| a.name.clone())).collect()
}

/// `part` : « gestes », « secours » ou « jeux », pour les essayer en même temps sur plusieurs machines.
pub fn run(part: &str) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // Une de ces machines ouvre toute seule cette fenêtre, qui prend les touches de l'essai.
    kill(&["wsl.exe"]);
    tidy();
    // Ce que fait cette machine, sans GlassDesk.
    keys("win");
    let t = soon(2500, theirs);
    check(t.is_some(), &format!("sans GlassDesk, la touche ouvre le menu de Windows : {t:?} ms"));
    pause(500);
    photo("60-menu-de-windows");
    tidy();

    let shared = settings(Look::Island, true);
    shared.config.lock().city = Some(crate::menu::meteo::City { name: "Lyon".into(), latitude: 45.75, longitude: 4.85 });
    // Allumée comme chez tout le monde, disques encore en cours de lecture compris.
    shared.config.lock().find = part != "bouton" && part != "gene";
    let start = Instant::now();
    let desk = Desk::start(shared.clone());
    let t = until(20, || WATCHING.load(Ordering::Relaxed) && !stock().apps.is_empty());
    check(t.is_some(), &format!("prêt en {t:?}, {} applications", stock().apps.len()));
    until(15, || *shared.bar.lock() == Bar::Dressed);
    pause(1500);
    if part == "jeux" {
        games(&shared, &desk)?;
        desk.close();
        return Ok(());
    }
    if part == "gene" {
        hinders(&shared, &desk)?;
        desk.close();
        return Ok(());
    }
    if part == "recherche" {
        everywhere(&shared, &desk)?;
        desk.close();
        return Ok(());
    }
    if part == "bouton" {
        moving(&shared, &desk);
        desk.close();
        return Ok(());
    }
    if part == "debut" {
        for i in 0..4 {
            let n = SEEN.lock().1.len();
            keys("win");
            let ok = soon(1500, ours).is_some();
            pause(500);
            let both = theirs();
            check(ok && ours() && !both, &format!("ouverture {i} : le nôtre {ok}, puis {}, celui de Windows {both}, {} dessinées", ours(), SEEN.lock().1.len() - n));
            if !ok || !ours() || both {
                why(&format!("61-raté-{i}"));
            }
            tidy();
            pause(700);
        }
        prompt();
        desk.close();
        return Ok(());
    }
    if part != "secours" {
        gestures(&shared, start);
    }
    if part != "gestes" {
        rescue(&shared, desk)?;
    }
    prompt();
    Ok(())
}

/// Le parcours des disques gêne-t-il ? Les mêmes gestes sans lui, puis pendant la toute première lecture de cette machine.
fn hinders(shared: &Arc<Shared>, desk: &Desk) -> Result<()> {
    use crate::win::partout::essai::{FOLDERS, WALKING};
    let guinea = std::env::current_dir()?.join("essai").join("cobaye.exe");
    let folders = || FOLDERS.load(Ordering::Relaxed);
    let round = |n: usize| -> Result<(usize, Vec<u128>, Vec<u128>)> {
        let (mut whole, mut opened, mut launched) = (0, vec![], vec![]);
        for _ in 0..n {
            // La première lettre part 18 ms après la touche : personne ne tape aussi vite.
            let t = Instant::now();
            keys("win");
            write("note");
            whole += is("recherche=note ") as usize;
            opened.push(t.elapsed().as_millis());
            keys("esc");
            soon(700, || !ours());
            pause(130);
        }
        for _ in 0..12 {
            let t = Instant::now();
            std::process::Command::new(&guinea).spawn()?;
            soon(9000, || shown().iter().any(|w| w.starts_with("cobaye.exe") && w.contains("depuis")));
            launched.push(t.elapsed().as_millis());
            kill(&["cobaye.exe"]);
            pause(250);
        }
        opened.sort();
        launched.sort();
        Ok((whole, opened, launched))
    };
    // Une fois pour rien : tout est plus lent la première fois.
    round(3)?;
    let n = 60;
    let a = round(n)?;
    shared.config.lock().find = true;
    desk.dress();
    let t = until(10, || WALKING.load(Ordering::Relaxed) && folders() > 20);
    let from = folders();
    let b = round(n)?;
    let still = WALKING.load(Ordering::Relaxed);
    let say = |(w, o, l): &(usize, Vec<u128>, Vec<u128>)| format!("{w} mots entiers sur {n}, la moitié en moins de {} ms, un sur dix en plus de {} ; un logiciel ouvert en {} ms, au pire {}", o[o.len() / 2], o[o.len() * 9 / 10], l[l.len() / 2], l[l.len() - 1]);
    info(&format!("sans parcours : {}", say(&a)));
    info(&format!("pendant       : {} ({from} dossiers au début, {} à la fin, fini : {})", say(&b), folders(), !still));
    let half = |v: &[u128]| v[v.len() / 2] as f64;
    check(t.is_some() && b.0 + 1 >= a.0 && half(&b.1) < half(&a.1) * 1.35 + 20.0 && half(&b.2) < half(&a.2) * 1.35 + 60.0, "la lecture des disques ne ralentit ni la frappe, ni l'ouverture d'un logiciel");
    prompt();
    Ok(())
}

/// Des logiciels que Windows ne connaît pas, posés dans des dossiers : trouvés, ouverts, épinglés, puis effacés.
/// Celui de l'essai, `cobaye.exe`, montre dans son titre le dossier d'où il est parti.
fn everywhere(shared: &Arc<Shared>, desk: &Desk) -> Result<()> {
    use crate::win::partout::essai::{AT_ONCE, FOLDERS, WALKING};
    let home = std::path::PathBuf::from(std::env::var("USERPROFILE")?);
    let guinea = std::env::current_dir()?.join("essai").join("cobaye.exe");
    let put = |to: std::path::PathBuf| -> Result<std::path::PathBuf> {
        std::fs::create_dir_all(to.parent().unwrap())?;
        std::fs::copy(&guinea, &to)?;
        Ok(to)
    };
    let known = || stock().more.found.iter().map(|f| format!("{:?} {} ({}) {}", f.kind, f.app.name, f.place, f.score)).collect::<Vec<_>>();
    // Attend la réponse des disques à ce qui est tapé.
    let answered = |t: &str| soon(4000, || stock().more.asked == t);
    let first = || stock().more.found.first().map(|f| f.app.id.to_lowercase()).unwrap_or_default();
    let walking = || WALKING.load(Ordering::Relaxed);
    let folders = || FOLDERS.load(Ordering::Relaxed);
    let noms = crate::config::store().join("noms.bin");
    // En Mo, tel que Windows le donne.
    let memory = || -> f64 {
        let what = format!("(Get-Process -Id {}).PrivateMemorySize64 / 1MB", std::process::id());
        let done = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &what]).output();
        done.ok().and_then(|d| String::from_utf8_lossy(&d.stdout).trim().replace(',', ".").parse().ok()).unwrap_or_default()
    };

    println!("--- la toute première fois");
    let start = Instant::now();
    open();
    write("rocket");
    let t = until(60, || first().ends_with("rocket arena\\start.exe"));
    let early = walking();
    pause(250);
    check(t.is_some() && (early || start.elapsed() < Duration::from_secs(20)), &format!("trouvé en {t:?}, sans attendre la fin du parcours, après {} dossiers : {:?}", folders(), known()));
    picture("64-premiere-lecture");
    tidy();
    let t = until(600, || !walking() && !stock().looking);
    check(t.is_some(), &format!("tous les disques parcourus, {:.0?} après l'ouverture", start.elapsed()));
    let heavy = memory();
    info(&format!("liste gardée : {} Ko", std::fs::metadata(&noms).map(|m| m.len() / 1024).unwrap_or_default()));
    let l = load(Duration::from_secs(6));
    check(l < 4.0, &format!("les disques parcourus, il ne coûte presque plus rien : {l:.1} % d'un cœur"));

    println!("--- des logiciels que Windows ne connaît pas");
    open();
    write("zephyr");
    let t = answered("zephyr");
    check(t.is_some() && first().ends_with("outil zephyr\\zephyr.exe"), &format!("dans un dossier des téléchargements, en {t:?} ms : {:?}", known()));
    let icon = soon(3000, || stock().more.found.first().is_some_and(|f| f.app.icon.is_some()));
    check(icon.is_some(), &format!("avec son image, {icon:?} ms plus tard"));
    picture("65-logiciel-trouve");
    keys("entrée");
    let t = until(12, || shown().iter().any(|w| w.starts_with("zephyr.exe") && w.contains("depuis") && w.to_lowercase().ends_with("outil zephyr")));
    check(t.is_some() && !ours(), &format!("Entrée l'ouvre en {t:?}, depuis son propre dossier : {:?}", shown().iter().filter(|w| w.contains("depuis")).collect::<Vec<_>>()));
    let t = until(4, || describe(front()).starts_with("zephyr.exe"));
    check(t.is_some(), &format!("devant les autres : {}", describe(front())));
    kill(&["zephyr.exe"]);
    pause(500);
    open();
    let t = soon(4000, || stock().recent.first().is_some_and(|r| r.0.to_lowercase().ends_with("zephyr.exe")) && stock().extra.iter().any(|a| a.name == "zephyr"));
    check(t.is_some(), "il est dans les dernières utilisées");
    picture("66-logiciel-deja-utilise");
    // Son nom ne dit rien, celui de son dossier si : Entrée ouvre le jeu, pas le dossier.
    write("rocket");
    let t = answered("rocket");
    // « start » ne dirait rien à personne.
    let named = stock().more.found.first().is_some_and(|f| f.app.name == "Rocket Arena");
    check(t.is_some() && named && first().ends_with("rocket arena\\start.exe"), &format!("par le nom de son dossier, qu'il prend : {:?}", known()));
    keys("entrée");
    let t = until(12, || shown().iter().any(|w| w.starts_with("start.exe") && w.contains("depuis")));
    check(t.is_some(), &format!("Entrée ouvre le logiciel, et non le dossier, en {t:?}"));
    kill(&["start.exe"]);
    pause(500);
    // Arrivé après le parcours des disques.
    let new = put(home.join("Desktop").join("Nouveau Truc.exe"))?;
    pause(8500);
    open();
    pause(900);
    write("nouveau truc");
    let t = answered("nouveau truc");
    check(t.is_some() && first().eq_ignore_ascii_case(&new.to_string_lossy()), &format!("posé à l'instant sur le bureau, déjà trouvé : {:?}", known()));
    tidy();

    println!("--- fichiers, dossiers, réglages");
    open();
    write("facture zephyr");
    let t = answered("facture zephyr");
    check(t.is_some() && first().ends_with("facture zephyr.txt"), &format!("un document : {:?}", known()));
    keys("entrée");
    let t = until(12, || shown().iter().any(|w| w.to_lowercase().contains("notepad") && w.contains("Facture")));
    check(t.is_some(), &format!("ouvert avec son application en {t:?}"));
    pause(700);
    kill(&["notepad.exe", "Notepad.exe"]);
    pause(500);
    open();
    write("telechargements");
    let t = answered("telechargements");
    check(t.is_some() && first() == home.join("Downloads").to_string_lossy().to_lowercase(), &format!("le dossier des téléchargements, par le nom que tout le monde lui donne : {:?}", known()));
    tidy();
    open();
    write("bluetooth");
    answered("bluetooth");
    picture("67-reglage");
    let had = shown();
    keys("entrée");
    let t = until(15, || shown().iter().any(|w| !had.contains(w) && (w.contains("ApplicationFrame") || w.contains("SystemSettings"))));
    // Le temps que Windows finisse de l'ouvrir.
    pause(3500);
    check(t.is_some(), &format!("un réglage de Windows, ouvert en {t:?} : {:?}", shown().iter().filter(|w| !had.contains(w)).collect::<Vec<_>>()));
    photo("68-reglage-ouvert");
    kill(&["SystemSettings.exe"]);
    pause(700);
    open();
    write("zzqqxx");
    answered("zzqqxx");
    pause(1200);
    check(stock().more.found.is_empty() && !walking() && ours(), "un mot qui n'existe pas : rien d'autre qu'internet, rien ne part, et les disques, lus à l'instant, ne sont pas relus");
    picture("69-rien");
    tidy();

    println!("--- ce que Windows ouvre autrement");
    // Un genre de fichier que personne ne connaît : Windows demande avec quoi l'ouvrir.
    let odd = home.join("Desktop").join("Etrange.zephyrus");
    std::fs::write(&odd, "?")?;
    let ok = crate::win::applis::launch(&odd.to_string_lossy(), false);
    // Cette fenêtre-là n'est dans aucune liste de Windows, mais elle passe devant.
    let t = until(12, || describe(front()).to_lowercase().starts_with("openwith.exe"));
    pause(600);
    photo("76-ouvrir-avec");
    check(ok && t.is_some(), &format!("un fichier que rien ne sait ouvrir : Windows demande avec quoi, en {t:?} ({ok}) : {}", describe(front())));
    kill(&["OpenWith.exe"]);
    let _ = std::fs::remove_file(&odd);
    pause(400);
    // Chacun des outils de la liste, l'un après l'autre. Un avertissement de cette machine prend la place de l'un d'eux.
    kill(&["SystemPropertiesPerformance.exe"]);
    pause(300);
    let (mut lost, mut slow) = (vec![], vec![]);
    for (name, open, _) in crate::menu::reglages::ALL.iter().filter(|a| !a.1.contains(':')) {
        let had: Vec<isize> = visible().iter().map(|h| h.0 as isize).collect();
        let ok = crate::win::applis::launch(open, false);
        let t = until(9, || visible().iter().any(|h| !had.contains(&(h.0 as isize)) && describe(*h).split(" / ").nth(2).is_some_and(|t| !t.is_empty())));
        if !ok || t.is_none() {
            lost.push(format!("{name} ({open}) : {ok}, {t:?}, devant : {}", describe(front())));
            // Chaque photo a son numéro : les deux premiers ratés suffisent.
            if lost.len() <= 2 {
                photo(&format!("7{}-outil-{}", 7 + lost.len(), open.replace('.', "-")));
            }
        }
        slow.push(t.map_or(0.0, |t| t.as_secs_f32()));
        kill(&["mmc.exe", "control.exe", "rundll32.exe", "regedit.exe", "msconfig.exe", "msinfo32.exe", "dxdiag.exe", "winver.exe", "SystemPropertiesAdvanced.exe", "SystemPropertiesProtection.exe"]);
        visible().into_iter().filter(|h| !had.contains(&(h.0 as isize)) && describe(*h).contains("CabinetWClass")).for_each(|h| finish(h.0 as isize));
        pause(350);
    }
    check(lost.is_empty(), &format!("les {} outils de Windows s'ouvrent, en {slow:.1?} s ; manquent : {lost:?}", slow.len()));
    tidy();

    // Un nom dans une autre écriture se lit aussi.
    let far = put(home.join("Desktop").join("僕のヒーロー mhurtest.exe"))?;
    pause(8500);
    open();
    pause(900);
    write("mhurtest");
    let t = answered("mhurtest");
    pause(900);
    picture("77-nom-japonais");
    check(t.is_some() && first().ends_with("mhurtest.exe"), &format!("un nom japonais : {:?}", known()));
    tidy();
    let _ = std::fs::remove_file(far);

    println!("--- la frappe");
    // Chaque lettre, de la touche à la réponse des disques.
    open();
    let mut slow = vec![];
    for (i, _) in "microsoft".char_indices() {
        let t = Instant::now();
        write(&"microsoft"[i..i + 1]);
        let ok = soon(4000, || stock().more.asked == "microsoft"[..=i]).is_some();
        slow.push(if ok { t.elapsed().as_millis() } else { 9999 });
    }
    let worst = slow.iter().copied().max().unwrap_or_default();
    check(worst < 450, &format!("la réponse suit chaque lettre : {slow:?} ms"));
    picture("70-beaucoup");
    let n = stock().more.found.len();
    check((4..=26).contains(&n), &format!("{n} réponses, pas des milliers"));
    tidy();

    println!("--- ce qui vient d'arriver, loin des téléchargements");
    put("C:\\Jeux\\Nouvelle Galaxie\\galaxie.exe".into())?;
    AT_ONCE.store(true, Ordering::Relaxed);
    open();
    write("galaxie");
    answered("galaxie");
    let none = !first().ends_with("galaxie.exe");
    let read = soon(3000, || stock().looking);
    picture("71-relecture");
    let t = until(60, || first().ends_with("nouvelle galaxie\\galaxie.exe"));
    check(none && read.is_some() && t.is_some() && ours(), &format!("inconnu, les disques sont relus au bout de {read:?} ms, et il apparaît tout seul en {t:?}, après {} dossiers : {:?}", folders(), known()));
    picture("72-trouve-tout-seul");
    keys("esc");
    AT_ONCE.store(false, Ordering::Relaxed);
    let t = soon(3000, || !walking());
    check(t.is_some() && noms.exists(), &format!("le menu fermé, plus personne n'attend : le parcours s'arrête en {t:?} ms"));

    println!("--- le clic droit");
    pause(500);
    open();
    write("zephyr");
    answered("zephyr");
    pause(500);
    press(200.0, 115.0, true);
    pause(500);
    picture("73-clic-droit-logiciel");
    press(260.0, 139.0, false);
    let id = stock().more.found.first().map(|f| f.app.id.clone()).unwrap_or_default();
    let t = soon(3000, || shared.config.lock().pins.as_ref().is_some_and(|p| p.last() == Some(&id)));
    check(t.is_some() && stock().extra.iter().any(|a| a.id == id), &format!("épinglé : {:?}", shared.config.lock().pins.as_ref().and_then(|p| p.last().cloned())));
    press(200.0, 115.0, true);
    pause(500);
    press(260.0, 211.0, false);
    let t = until(12, || shown().iter().any(|w| w.contains("CabinetWClass") && w.contains("Outil Zephyr")));
    check(t.is_some(), &format!("montré dans son dossier en {t:?} : {:?}", shown().iter().filter(|w| w.contains("CabinetWClass")).collect::<Vec<_>>()));
    pause(900);
    photo("74-montre-dans-son-dossier");
    visible().into_iter().filter(|h| describe(*h).contains("CabinetWClass")).for_each(|h| finish(h.0 as isize));
    pause(800);
    open();
    pause(700);
    picture("75-logiciel-epingle");
    tidy();

    println!("--- effacé, puis éteint");
    std::fs::remove_dir_all(home.join("Downloads").join("Outil Zephyr"))?;
    open();
    write("zephyr");
    answered("zephyr");
    pause(300);
    check(!known().iter().any(|f| f.starts_with("Program")), &format!("effacé du disque, il n'est plus proposé : {:?}", known()));
    tidy();
    pause(300);
    open();
    let t = soon(5000, || !stock().extra.iter().any(|a| a.id == id));
    check(t.is_some(), "ni montré parmi les épinglées");
    tidy();
    shared.config.lock().find = false;
    desk.dress();
    let t = soon(3000, || !stock().wide && !noms.exists());
    open();
    write("rocket");
    pause(700);
    check(t.is_some() && stock().more.found.is_empty(), &format!("éteint dans les options, la liste est effacée en {t:?} ms, et il ne cherche plus que les applications"));
    info(&format!("mémoire : {heavy:.0} Mo avec la liste, {:.0} Mo sans", memory()));
    tidy();

    println!("--- pendant un jeu");
    shared.config.lock().find = true;
    desk.dress();
    let t = soon(3000, || walking() && folders() > 40);
    let game = Game::start(super::menu::Kind::Borderless)?;
    pause(2500);
    let a = folders();
    pause(5000);
    let b = folders();
    check(t.is_some() && game.is_front() && walking() && b == a, &format!("rallumé, tout est relu ; un jeu arrive devant, et le parcours s'arrête : {a} dossiers, puis {b} cinq secondes plus tard"));
    drop(game);
    let t = soon(4000, || folders() > b);
    check(t.is_some(), &format!("le jeu fermé, il reprend en {t:?} ms"));
    let l = load(Duration::from_secs(6));
    info(&format!("pendant le parcours, à pleine vitesse, barre comprise : {l:.0} % d'un cœur"));
    let _ = std::fs::remove_file(new);
    prompt();
    Ok(())
}

/// Une application qui s'ouvre ou se ferme décale toute la barre. Le bouton Démarrer, déplacé, est-il encore à nous ?
fn moving(shared: &Shared, desk: &Desk) {
    let looks = [Look::Island, Look::Clear, Look::Plain];
    let (mut wrong, mut moves, mut extra, n) = (vec![], 0, None, 60);
    for i in 0..n {
        if i % 20 == 0 {
            shared.config.lock().look = looks[i / 20 % 3];
            desk.dress();
            pause(1500);
        }
        let from = start_button();
        extra = match extra.take() {
            Some(h) => {
                finish(h);
                None
            }
            None => Some(fake(WINDOW_EX_STYLE(0), WS_OVERLAPPEDWINDOW, 420, 300)),
        };
        let wait = [90, 200, 350, 600, 1000][i % 5];
        pause(wait);
        let Some((x, y)) = start_button() else { continue };
        moves += (from != Some((x, y))) as u32;
        // Droit dessus, sans passer par le reste de la barre : la survoler la ferait se redessiner.
        mouse_to(x, y);
        pause(30);
        button(MOUSEEVENTF_LEFTDOWN, 0);
        pause(40);
        button(MOUSEEVENTF_LEFTUP, 0);
        let mine = soon(1500, ours).is_some();
        if !mine || theirs() {
            wrong.push((i, wait, x));
            photo(&format!("79-bouton-manque-{i}"));
        }
        mouse_to(520, 300);
        tidy();
        pause(250);
    }
    extra.into_iter().for_each(finish);
    check(wrong.is_empty() && moves > n as u32 / 2, &format!("la barre a bougé {moves} fois sur {n} : le bouton a manqué {} fois {wrong:?}", wrong.len()));
}

/// Ouvrir, chercher, ranger, et tout ce que Windows doit continuer à faire.
fn gestures(shared: &Shared, start: Instant) {
    let t = until(40, || stock().apps.iter().all(|a| a.icon.is_some()) || start.elapsed() > Duration::from_secs(50));
    let none: Vec<String> = stock().apps.iter().filter(|a| a.icon.is_none()).map(|a| a.name.clone()).collect();
    check(none.len() * 10 < stock().apps.len(), &format!("images prêtes en {t:?}, il en manque {} : {none:?}", none.len()));

    println!("--- la touche Windows");
    let (mut mine, mut wrong, mut shut) = (0, 0, 0);
    for i in 0..6 {
        keys("win");
        let up = soon(1500, ours).is_some();
        mine += up as u32;
        if !up {
            info(&format!("à la pression {i}, devant : {} ; {}", describe(front()), state()));
        }
        for _ in 0..5 {
            wrong += theirs() as u32;
            pause(50);
        }
        if i == 0 {
            is("montré=100");
            let (x, y) = at(320.0, 260.0);
            go(x, y);
            picture("61-notre-menu");
        }
        keys("win");
        shut += soon(700, || !ours()).is_some() as u32;
        pause(200);
    }
    check(mine == 6 && shut == 6 && wrong == 0, &format!("la touche ouvre le nôtre {mine} fois sur 6 et le referme {shut} fois ; celui de Windows aperçu {wrong} fois"));
    let times = std::mem::take(&mut SEEN.lock().1);
    let slow = times.iter().copied().fold(0f32, f32::max);
    check(slow < 300.0, &format!("ouvertures en {times:.0?} ms"));

    println!("--- la recherche");
    let mut got = 0;
    for _ in 0..5 {
        keys("win");
        // Aussitôt après la touche, sans attendre que le menu soit là.
        write("note");
        let whole = is("recherche=note ");
        got += whole as u32;
        if !whole {
            info(&format!("reçu : {} ; devant : {}", state(), describe(front())));
        }
        keys("esc");
        soon(700, || !ours());
        pause(150);
    }
    check(got == 5, &format!("tapé aussitôt après la touche, rien ne se perd : {got} fois sur 5"));
    open();
    write("notep");
    let typed = is("recherche=notep ");
    picture("62-recherche");
    let had = shown();
    keys("entrée");
    let t = until(12, || shown().iter().any(|s| !had.contains(s) && s.to_lowercase().contains("notepad")));
    check(typed && t.is_some() && !ours(), &format!("Entrée ouvre la première trouvée en {t:?}"));
    let t = until(4, || describe(front()).to_lowercase().contains("notepad"));
    check(t.is_some(), &format!("elle s'ouvre devant : {}", describe(front())));
    pause(400);
    open();
    let t = soon(3000, || stock().recent.first().is_some_and(|r| r.0.to_lowercase().contains("notepad")));
    check(t.is_some(), &format!("elle est la dernière utilisée : {:?}", named(&stock().recent.iter().take(4).map(|r| r.0.clone()).collect::<Vec<_>>())));
    picture("63-derniere-utilisee");
    keys("esc");
    let t = soon(1500, || describe(front()).to_lowercase().contains("notepad"));
    check(t.is_some(), &format!("Échap rend la main à la fenêtre d'avant : {}", describe(front())));
    kill(&["notepad.exe", "Notepad.exe"]);
    pause(600);

    println!("--- les clics à côté");
    open();
    click(90, 120, false);
    check(soon(700, || !ours()).is_some(), "un clic à côté le ferme");
    pause(300);
    // Dans l'ombre du panneau : le menu se ferme, et le clic atteint la fenêtre qui est dessous.
    let mine = plain_window();
    open();
    let (x, y) = at(-20.0, 200.0);
    keys("esc");
    pause(500);
    for held in [30, 350] {
        // Tout disparaît puis revient : une autre fenêtre est peut-être passée devant.
        keys("win+d");
        pause(700);
        keys("win+d");
        pause(900);
        let under = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
        open();
        go(x, y);
        button(MOUSEEVENTF_LEFTDOWN, 0);
        pause(held);
        button(MOUSEEVENTF_LEFTUP, 0);
        let t = soon(1500, || front() == under && !ours());
        let free = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } >= 0;
        check(t.is_some() && free, &format!("un clic de {held} ms juste au bord le ferme aussi, et atteint la fenêtre dessous : {}", describe(front())));
        pause(300);
    }
    finish(mine);
    pause(400);

    println!("--- les raccourcis, pendant ce temps");
    for (k, what) in [("win+e", "cabinetwclass"), ("win+r", "#32770"), ("win+i", "settings")] {
        let had = shown();
        keys(k);
        let t = until(7, || shown().iter().any(|s| !had.contains(s) && s.to_lowercase().contains(what)));
        pause(300);
        check(t.is_some() && !ours() && !theirs(), &format!("{k} marche comme avant : {t:?}"));
        if k == "win+r" {
            keys("esc");
        }
    }
    kill(&["SystemSettings.exe"]);
    keys("win+d");
    pause(700);
    check(!ours() && !theirs(), &format!("win+d : devant, {}", describe(front())));
    // Ctrl + Échap ouvre toujours celui de Windows, et la touche le referme sans ouvrir le nôtre.
    keys("ctrl+esc");
    let t = soon(2500, theirs);
    pause(700);
    keys("win");
    let u = soon(2500, || !theirs());
    pause(300);
    check(t.is_some() && u.is_some() && !ours(), &format!("le menu de Windows, ouvert par Ctrl + Échap en {t:?} ms, se referme avec la touche"));
    tidy();
    // Une touche Windows dont le relâchement n'est jamais vu, comme après Windows + L.
    key(VK_LWIN, false);
    pause(20);
    keys("maj");
    pause(1400);
    unsafe {
        // Relâchée sans passer par nous.
        let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_LWIN, dwFlags: KEYEVENTF_KEYUP | KEYEVENTF_EXTENDEDKEY, dwExtraInfo: 0x474c4153, ..Default::default() } } };
        SendInput(&[i], std::mem::size_of::<INPUT>() as i32);
    }
    pause(300);
    check(open() && !theirs(), "après un relâchement perdu, la touche marche dès la première fois");
    tidy();

    println!("--- ranger, défiler");
    open();
    let was = stock().pins.clone();
    let n = named(&was).len();
    let (a, b) = (pin(0), pin(2.min(n - 1)));
    let ((x, y), (u, v)) = (at(a.0, a.1), at(b.0, b.1));
    go(x, y);
    button(MOUSEEVENTF_LEFTDOWN, 0);
    pause(250);
    for i in 1..=14 {
        mouse_to(x + (u - x) * i / 14, y + (v - y) * i / 14);
        pause(30);
    }
    let held = is("déplace=true");
    picture("65-deplacement");
    button(MOUSEEVENTF_LEFTUP, 0);
    let t = soon(3000, || stock().pins != was);
    let now = stock().pins.clone();
    check(held && t.is_some() && ours() && now.len() == was.len() && now.iter().position(|p| *p == was[0]) == Some(2.min(n - 1)) && shared.config.lock().pins.as_ref() == Some(&now), &format!("la première, glissée à la troisième place : {:?}", named(&now).iter().take(4).collect::<Vec<_>>()));
    press(pin(1).0, pin(1).1, true);
    let asked = is("choix=true");
    picture("66-clic-droit");
    // Le premier choix, juste sous la souris.
    press(pin(1).0 + 40.0, pin(1).1 + 24.0, false);
    let t = soon(3000, || stock().pins.len() == now.len() - 1);
    check(asked && t.is_some() && !stock().pins.contains(&now[1]) && ours(), &format!("un clic droit, puis « Retirer des épinglées » : {:?}", named(&stock().pins).iter().take(4).collect::<Vec<_>>()));
    keys("tab");
    let all = is("toutes=true");
    let (x, y) = at(300.0, 330.0);
    go(x, y);
    SEEN.lock().2.clear();
    for _ in 0..6 {
        button(MOUSEEVENTF_WHEEL, -120);
        pause(60);
    }
    let down = soon(3500, || state().split("liste=").nth(1).and_then(|l| l.split(' ').next()?.parse::<f32>().ok()).is_some_and(|l| l > 300.0));
    let frames = std::mem::take(&mut SEEN.lock().2);
    let (n, mean) = (frames.len().max(1), frames.iter().map(|f| f.1).sum::<f32>() / frames.len().max(1) as f32);
    let span = frames.first().zip(frames.last()).map_or(0.0, |(a, b)| (b.0 - a.0).as_secs_f32());
    info(&format!("pendant le défilement : {n} images en {span:.2} s, {mean:.1} ms de travail chacune"));
    picture("67-toutes");
    check(all && down.is_some(), &format!("la liste complète défile à la molette : {}", state()));
    keys("esc");
    pause(300);

}

/// La musique, la météo, l'arrêt, le bouton, puis tout ce qui peut mal tourner.
fn rescue(shared: &Arc<Shared>, desk: Arc<Desk>) -> Result<()> {
    println!("--- la musique et la météo");
    let f = Fake::new()?;
    let t = heard(&f, "Nightcall", "Kavinsky", [226, 104, 32], 14000);
    check(t.is_some(), &format!("la musique arrive dans le menu en {t:?}"));
    let t = until(12, || stock().weather.is_some());
    check(t.is_some(), &format!("la météo de Lyon, en {t:?} : {:?}", stock().weather));
    if !open() || !ours() || theirs() {
        check(false, "le menu ne s'est pas ouvert comme prévu");
        why("61-raté");
        tidy();
        open();
    }
    picture("68-musique-et-meteo");
    // Les boutons sont juste à gauche du trait, lui-même à gauche de l'arrêt.
    let (off, tracks) = crate::menu::buttons(stock().sleep);
    let y = 566.0 - 36.0;
    press(tracks[1].x, y, false);
    f.got("pause");
    press(tracks[2].x, y, false);
    f.got("suivant");
    let t = until(4, || stock().song.as_ref().is_some_and(|s| !s.playing));
    check(ours() && t.is_some(), "en pause, et le menu reste ouvert");
    // Changer de ville : un clic sur la météo, puis quelques lettres.
    press(190.0, y, false);
    let found = is("ville=true");
    write("marseille");
    let t = until(12, || stock().towns.as_ref().is_some_and(|t| t.asked == "marseille" && t.found.as_ref().is_some_and(|f| !f.is_empty())));
    picture("69-ville");
    keys("entrée");
    let u = until(12, || shared.config.lock().city.as_ref().is_some_and(|c| c.name == "Marseille") && stock().weather.is_some());
    check(found && t.is_some() && u.is_some() && ours(), &format!("Marseille trouvée en {t:?}, sa météo en {u:?} : {:?}", stock().weather));
    keys("esc");
    pause(400);

    println!("--- éteindre et redémarrer");
    open();
    press(off[0].x, y, false);
    let asked = is("question=Some(Off)");
    picture("70-eteindre");
    // « Annuler », puis on recommence et on confirme.
    press(640.0 - 306.0 + 78.0, 566.0 - 72.0 - 12.0 - 34.0, false);
    check(asked && is("question=None") && ours(), "éteindre demande confirmation, et « Annuler » ne fait rien");
    press(off[1].x, y, false);
    let asked = is("question=Some(Restart)");
    press(640.0 - 306.0 + 206.0, 566.0 - 72.0 - 12.0 - 34.0, false);
    let t = soon(3000, || !ours());
    pause(900);
    check(asked && t.is_some(), "redémarrer demande confirmation, puis Windows accepte (demande annulée aussitôt)");

    if std::env::var_os("GLASSDESK_COURT").is_some() {
        prompt();
        desk.close();
        return Ok(());
    }
    println!("--- le bouton Démarrer");
    tidy();
    for look in [Look::Island, Look::Clear, Look::Plain] {
        shared.config.lock().look = look;
        desk.dress();
        pause(1500);
        let Some((x, y)) = start_button() else {
            check(false, "bouton Démarrer introuvable");
            break;
        };
        let mut ok = 0;
        for i in 0..4 {
            // Les applications qui s'ouvrent ou se ferment déplacent toute la barre.
            let (x, y) = start_button().unwrap_or((x, y));
            click(x, y, false);
            ok += (soon(1500, || ours() == (i % 2 == 0)).is_some() && !theirs()) as u32;
            if i == 0 {
                is("montré=100");
                picture(&format!("7{}-bouton-{}", 1 + look as u32, format!("{look:?}").to_lowercase()));
            }
            pause(450);
        }
        check(ok == 4, &format!("{look:?} : un clic à {x} l'ouvre, un autre le ferme, {ok} fois sur 4"));
        tidy();
    }
    if let Some((x, y)) = start_button() {
        let had = shown();
        click(x, y, true);
        pause(1500);
        let new: Vec<String> = shown().into_iter().filter(|s| !had.contains(s)).collect();
        check(!new.is_empty() && !ours() && !theirs(), &format!("le clic droit garde le menu de Windows : {new:?}"));
        photo("75-clic-droit-bouton");
        keys("esc");
        pause(400);
    }

    // Un écran plus grand, puis de nouveau le petit : le menu suit.
    shared.config.lock().look = Look::Island;
    desk.dress();
    for (w, h) in [(1920, 1080), (1024, 768)] {
        super::musique::size(w, h);
        pause(3500);
        let up = open();
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(window(), &mut r);
        }
        let real = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        check(up && ((r.left + r.right) / 2 - real / 2).abs() < 3, &format!("écran de {real} points de large : le menu est au milieu, de {} à {}", r.left, r.right));
        if w > 1024 {
            let (x, y) = at(320.0, 180.0);
            go(x, y);
            pause(700);
            picture("76-grand-ecran");
            keys("esc");
            pause(400);
            // Tout agrandi une fois et demie, comme sur beaucoup de portables.
            if zoom(2) {
                let up = open();
                unsafe {
                    let _ = GetWindowRect(window(), &mut r);
                }
                // Un clic doit encore tomber juste.
                press(142.0, 99.0, false);
                let hit = is("toutes=true");
                picture("78-agrandi");
                check(up && hit && (r.right - r.left - 1104).abs() < 3, &format!("à 150 %, le menu fait {} points de large, et les clics tombent juste", r.right - r.left));
                keys("esc");
                pause(400);
                zoom(0);
            }
        }
        keys("esc");
        pause(400);
    }

    println!("--- pendant un jeu, l'interrupteur éteint, puis figé");
    let over = |on| {
        shared.config.lock().over = on;
        desk.dress();
    };
    over(false);
    let g = full();
    let t = until(4, || !WATCHING.load(Ordering::Relaxed));
    info(&format!("devant : {}", describe(front())));
    keys("win");
    let u = soon(2500, theirs);
    check(t.is_some() && u.is_some() && !ours(), &format!("jeu vu en {t:?} : plus rien n'est guetté, la touche ouvre celui de Windows"));
    tidy();
    finish(g);
    let t = until(4, || WATCHING.load(Ordering::Relaxed));
    pause(300);
    check(t.is_some() && open(), &format!("le jeu fermé, le nôtre revient en {t:?}"));
    tidy();
    over(true);
    unsafe {
        let _ = PostMessageW(Some(window()), FREEZE, WPARAM(4500), LPARAM(0));
    }
    pause(100);
    keys("win");
    let t = soon(2500, theirs);
    check(t.is_some(), &format!("à peine figé, il laisse Windows ouvrir le sien : {t:?} ms"));
    tidy();
    pause(600);
    keys("win");
    let t = soon(2500, theirs);
    check(t.is_some(), &format!("figé depuis longtemps, aussi : {t:?} ms"));
    tidy();
    pause(3200);
    check(!ours() && open(), "réveillé, il répond de nouveau, sans s'ouvrir en retard");
    tidy();

    FALL.store(true, Ordering::Relaxed);
    unsafe {
        let _ = PostMessageW(Some(window()), WM_NULL, WPARAM(0), LPARAM(0));
    }
    pause(500);
    keys("win");
    let t = soon(2500, theirs);
    tidy();
    let u = until(8, || WATCHING.load(Ordering::Relaxed) && !stock().apps.is_empty());
    pause(500);
    check(t.is_some() && u.is_some() && open(), &format!("tombé sur une erreur, Windows reprend la main en {t:?} ms, et il se relève en {u:?}"));
    tidy();

    // Une machine toute neuve met parfois plus d'une minute à les donner, la première fois.
    let t = until(100, || shared.config.lock().pins.is_some());
    check(t.is_some() && named(&stock().pins).len() >= 3, &format!("épinglées de Windows reprises, {t:?} plus tard : {:?}", named(&stock().pins)));

    println!("--- au repos, et l'interrupteur");
    // Le parcours des disques, encore en cours ici, a ses propres essais.
    shared.config.lock().find = false;
    desk.dress();
    pause(2500);
    let used = load(Duration::from_secs(4));
    check(used < 3.0, &format!("fermé, il ne coûte presque rien : {used:.1} % d'un cœur, barre comprise"));
    let theirs_too = |what: &str| {
        keys("win");
        let t = soon(2500, theirs);
        check(t.is_some() && !ours(), &format!("{what} : la touche ouvre celui de Windows en {t:?} ms"));
        tidy();
        pause(400);
        if let Some((x, y)) = start_button() {
            click(x, y, false);
            let t = soon(2500, theirs);
            check(t.is_some() && !ours(), &format!("{what} : le bouton aussi, en {t:?} ms"));
            tidy();
        }
    };
    shared.config.lock().menu = false;
    desk.dress();
    pause(900);
    theirs_too("interrupteur éteint");
    shared.config.lock().menu = true;
    desk.dress();
    let t = until(8, || WATCHING.load(Ordering::Relaxed));
    pause(700);
    check(t.is_some() && open(), &format!("rallumé, le nôtre revient en {t:?}"));
    tidy();
    desk.close();
    pause(700);
    theirs_too("GlassDesk fermé");

    println!("--- si GlassDesk plante");
    let mut p = std::process::Command::new(std::env::current_exe()?).arg("--essai-menu-seul").stdout(std::process::Stdio::null()).spawn()?;
    let t = until(25, || !window().is_invalid());
    pause(4000);
    keys("win");
    let up = soon(1500, ours).is_some();
    keys("esc");
    pause(300);
    let _ = p.kill();
    let _ = p.wait();
    pause(1500);
    check(t.is_some() && up, &format!("un autre GlassDesk, prêt en {t:?}, puis arrêté brutalement"));
    theirs_too("GlassDesk planté");

    // En dernier : sur ces machines, Windows pose ensuite une question qui reste devant tout le reste.
    if std::env::var_os("GLASSDESK_SANS_CAPTURE").is_some() {
        return Ok(());
    }
    println!("--- Windows + Maj + S");
    let desk = Desk::start(shared.clone());
    until(8, || WATCHING.load(Ordering::Relaxed));
    pause(800);
    let had = shown();
    keys("win+maj+s");
    let _ = until(6, || shown().iter().any(|s| !had.contains(s)));
    let new: Vec<String> = shown().into_iter().filter(|s| !had.contains(s)).collect();
    check(!ours() && !theirs(), &format!("il passe à Windows : {new:?}"));
    photo("77-win-maj-s");
    keys("esc");
    desk.close();
    Ok(())
}

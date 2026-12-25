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

fn soon(ms: u64, mut ok: impl FnMut() -> bool) -> Option<u128> {
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(ms) {
        if ok() {
            return Some(t.elapsed().as_millis());
        }
        pause(8);
    }
    None
}
fn info(t: &str) {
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
fn describe(h: HWND) -> String {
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
fn front() -> HWND {
    unsafe { GetForegroundWindow() }
}
/// Les fenêtres vraiment affichées.
fn shown() -> Vec<String> {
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
    v.into_iter().map(describe).collect()
}
/// Le menu de Windows est-il ouvert ?
fn theirs() -> bool {
    let says = unsafe { CoCreateInstance::<_, IAppVisibility>(&AppVisibility, None, CLSCTX_ALL).and_then(|a| a.IsLauncherVisible()) }.is_ok_and(|b| b.as_bool());
    says || shown().iter().any(|s| s.starts_with("StartMenuExperienceHost.exe") || s.starts_with("SearchHost.exe"))
}
fn window() -> HWND {
    unsafe { FindWindowW(w!("GlassDeskMenu"), None) }.unwrap_or_default()
}
/// Le nôtre est-il affiché, et devant ?
fn ours() -> bool {
    let h = window();
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
        !h.is_invalid() && IsWindowVisible(h).as_bool() && r.left > -30000 && front() == h
    }
}
fn state() -> String {
    SEEN.lock().0.clone()
}
/// Attend que le menu en soit là. Ces machines n'affichent que quelques images par seconde.
fn is(what: &str) -> bool {
    soon(3500, || state().contains(what)).is_some()
}
/// Le temps que l'écran montre la dernière image, puis une photo.
fn picture(name: &str) {
    pause(520);
    photo(name);
}
/// Le milieu du bouton Démarrer, là où il est en ce moment.
fn start_button() -> Option<(i32, i32)> {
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

fn send(i: INPUT) {
    unsafe { SendInput(&[i], std::mem::size_of::<INPUT>() as i32) };
}
fn key(vk: VIRTUAL_KEY, up: bool) {
    let mut f = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if matches!(vk, VK_LWIN | VK_RWIN | VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN) {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    send(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: f, ..Default::default() } } });
}
/// « win », « win+maj+s », « esc »…
fn keys(s: &str) {
    let all: Vec<VIRTUAL_KEY> = s.split('+').map(|k| match k {
        "win" => VK_LWIN,
        "maj" => VK_SHIFT,
        "ctrl" => VK_CONTROL,
        "esc" => VK_ESCAPE,
        "entrée" => VK_RETURN,
        "tab" => VK_TAB,
        "bas" => VK_DOWN,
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
fn write(t: &str) {
    for c in t.bytes() {
        let k = if c == b' ' { VK_SPACE } else { VIRTUAL_KEY(c.to_ascii_uppercase() as u16) };
        key(k, false);
        pause(9);
        key(k, true);
        pause(9);
    }
}
fn mouse_to(x: i32, y: i32) {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let to = |v: i32, m: i32| (v * 65536 + 32768) / m;
    send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: to(x, w), dy: to(y, h), dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, ..Default::default() } } });
}
fn button(f: MOUSE_EVENT_FLAGS, data: i32) {
    send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: f, mouseData: data as u32, ..Default::default() } } });
}
fn go(x: i32, y: i32) {
    for k in [18, 7, 2, 0] {
        mouse_to(x + k, y);
        pause(20);
    }
    pause(110);
}
fn click(x: i32, y: i32, right: bool) {
    go(x, y);
    button(if right { MOUSEEVENTF_RIGHTDOWN } else { MOUSEEVENTF_LEFTDOWN }, 0);
    pause(50);
    button(if right { MOUSEEVENTF_RIGHTUP } else { MOUSEEVENTF_LEFTUP }, 0);
    pause(60);
}
/// Un endroit du panneau, en points, tel qu'il est à l'écran.
fn at(x: f32, y: f32) -> (i32, i32) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(window(), &mut r);
    }
    // Le menu est au-dessus de la barre : sa marge du bas est fixe, et l'échelle s'en déduit.
    let k = (r.right - r.left) as f32 / (SIZE.x + 2.0 * AROUND);
    let top = r.bottom as f32 - (GAP + SIZE.y) * k;
    (r.left + ((AROUND + x) * k) as i32, (top + y * k) as i32)
}
fn press(x: f32, y: f32, right: bool) {
    let (x, y) = at(x, y);
    click(x, y, right);
}
/// Le milieu d'une épinglée.
fn pin(i: usize) -> (f32, f32) {
    (20.0 + 100.0 * (i % 6) as f32 + 50.0, 124.0 + 91.0 * (i / 6) as f32 + 36.0)
}

/// Ferme ce qui traîne : le menu de Windows, puis le nôtre.
fn tidy() {
    for _ in 0..3 {
        if !theirs() && !ours() {
            break;
        }
        keys("esc");
        pause(420);
    }
}
fn open() -> bool {
    keys("win");
    soon(1500, ours).is_some() && is("montré=100")
}
fn kill(names: &[&str]) {
    let mut c = std::process::Command::new("taskkill");
    for n in names {
        c.args(["/F", "/IM", n]);
    }
    let _ = c.stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).status();
}

fn settings(look: Look, menu: bool) -> Arc<Shared> {
    let shared = Arc::new(Shared { config: parking_lot::Mutex::new(Config::load()), ..Default::default() });
    let mut c = shared.config.lock();
    (c.look, c.menu) = (look, menu);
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
fn zoom(step: i32) -> bool {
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
fn plain_window() -> isize {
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
fn finish(h: isize) {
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
}

/// Le nom de ces applications.
fn named(ids: &[String]) -> Vec<String> {
    ids.iter().filter_map(|id| stock().apps.iter().find(|a| a.id == *id).map(|a| a.name.clone())).collect()
}

/// `part` : « gestes » ou « secours », pour les essayer en même temps sur deux machines. Sans rien, tout y passe.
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
    let start = Instant::now();
    let desk = Desk::start(shared.clone());
    let t = until(20, || WATCHING.load(Ordering::Relaxed) && !stock().apps.is_empty());
    check(t.is_some(), &format!("prêt en {t:?}, {} applications", stock().apps.len()));
    until(15, || *shared.bar.lock() == Bar::Dressed);
    pause(1500);
    if part != "secours" {
        gestures(&shared, start);
    }
    if part != "gestes" {
        rescue(&shared, desk)?;
    }
    Ok(())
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
    open();
    picture("68-musique-et-meteo");
    // Les boutons sont juste à gauche du trait, lui-même à gauche de l'arrêt.
    let end = 640.0 - 37.0 - if stock().sleep { 84.0 } else { 42.0 } - 32.0;
    let y = 566.0 - 36.0;
    press(end - 27.0 - 31.0, y, false);
    f.got("pause");
    press(end - 27.0, y, false);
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
    press(640.0 - 37.0, y, false);
    let asked = is("question=Some(Off)");
    picture("70-eteindre");
    // « Annuler », puis on recommence et on confirme.
    press(640.0 - 306.0 + 78.0, 566.0 - 72.0 - 12.0 - 34.0, false);
    check(asked && is("question=None") && ours(), "éteindre demande confirmation, et « Annuler » ne fait rien");
    press(640.0 - 37.0 - 42.0, y, false);
    let asked = is("question=Some(Restart)");
    press(640.0 - 306.0 + 206.0, 566.0 - 72.0 - 12.0 - 34.0, false);
    let t = soon(3000, || !ours());
    pause(900);
    check(asked && t.is_some(), "redémarrer demande confirmation, puis Windows accepte (demande annulée aussitôt)");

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

    println!("--- pendant un jeu, puis figé");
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

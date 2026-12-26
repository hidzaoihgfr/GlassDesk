//! L'écran de veille : lancé du menu, il couvre tous les écrans, s'en va au moindre geste, et laisse l'écran s'éteindre.
use super::menu::*;
use super::*;
use crate::win::economiseur::{self, FRAMES, SEEN, SHARP};
use crate::win::menu::stock;
use crate::win::touche::WATCHING;
use crate::win::veille;
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// Ses fenêtres, et leur place.
fn covers() -> Vec<(HWND, RECT)> {
    let (mut v, mut last) = (vec![], None);
    while let Some(h) = unsafe { FindWindowExW(None, last, w!("GlassDeskEcranDeVeille"), None) }.ok().filter(|h| !h.is_invalid()) {
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(h, &mut r);
            if IsWindowVisible(h).as_bool() {
                v.push((h, r));
            }
        }
        last = Some(h);
    }
    v
}
fn is_front() -> bool {
    covers().iter().any(|c| c.0 == front())
}
fn state() -> String {
    SEEN.lock().0.clone()
}
/// Où est l'heure, de 0 à 1.
fn place() -> Option<(f32, f32)> {
    let s = state();
    let one = |k: &str| s.split(' ').find_map(|p| p.strip_prefix(k)).and_then(|v| v.parse().ok());
    Some((one("x=")?, one("y=")?))
}
/// Le lance, et attend qu'il soit là, les premiers instants passés.
fn begin() -> bool {
    economiseur::start(false);
    let up = soon(5000, || is_front() && state().contains("heure=true")).is_some();
    pause(1300);
    up
}
/// Attend son départ : en combien de temps, et pourquoi.
fn end() -> (Option<u128>, &'static str) {
    let t = soon(4000, || covers().is_empty() && !economiseur::is_on());
    pause(250);
    (t, SEEN.lock().1)
}
fn spot() -> POINT {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}

pub fn run(part: &str) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    kill(&["wsl.exe"]);
    tidy();
    // Tout seul : après six secondes ici, au lieu de cinq minutes.
    std::env::set_var("GLASSDESK_REPOS", "6");
    let shared = settings(Look::Island, true);
    shared.config.lock().rest = false;
    let desk = Desk::start(shared.clone());
    until(20, || WATCHING.load(Ordering::Relaxed) && !stock().apps.is_empty());
    until(15, || *shared.bar.lock() == Bar::Dressed);
    pause(1500);
    if part == "sommeil" {
        return sleeps();
    }
    let w = HWND(plain_window() as *mut _);
    soon(2000, || front() == w);

    println!("--- depuis le menu Démarrer");
    let up = open();
    let b = *crate::menu::buttons(stock().sleep).0.last().context("aucun bouton")?;
    let (x, y) = at(b.x, b.y);
    go(x, y);
    pause(700);
    photo("85-bouton-ecran-de-veille");
    let t = Instant::now();
    press(b.x, b.y, false);
    let there = soon(5000, || is_front() && state().contains("heure=true"));
    info(&format!("là {:?} après le clic : {}", t.elapsed(), state()));
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let c = covers();
    check(up && there.is_some() && c.len() == 1 && (c[0].1.left, c[0].1.top, c[0].1.right, c[0].1.bottom) == (0, 0, sw, sh), &format!("le bouton le lance, devant tout, sur l'écran entier : {:?}", c.iter().map(|c| c.1).collect::<Vec<_>>()));
    pause(1600);
    photo("86-ecran-de-veille");
    let mut i = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetCursorInfo(&mut i) };
    check(!bar_is_seen() && !ours() && !theirs() && i.hCursor.is_invalid(), "ni barre des tâches, ni menu, ni souris par-dessus");
    let n = FRAMES.load(Ordering::Relaxed);
    pause(2000);
    info(&format!("{} images par seconde, dessinées sans carte graphique", (FRAMES.load(Ordering::Relaxed) - n) / 2));
    let a = place();
    pause(4000);
    let b = place();
    let far = a.zip(b).map(|(a, b)| ((a.0 - b.0) * sw as f32).hypot((a.1 - b.1) * sh as f32));
    check(far.is_some_and(|d| d > 0.5 && d < 40.0), &format!("en quatre secondes, l'heure s'est déplacée de {far:?} points"));

    println!("--- il s'en va");
    let p = spot();
    mouse_to(p.x + 2, p.y + 1);
    pause(900);
    check(economiseur::is_on(), "deux points de souris ne comptent pas : une table qui tremble");
    mouse_to(p.x + 60, p.y + 20);
    pause(60);
    info(&format!("souris en {:?}, au-dessus de {}", spot(), describe(unsafe { WindowFromPoint(spot()) })));
    let (t, why) = end();
    check(t.is_some() && why == "la souris" && front() == w, &format!("un vrai mouvement le fait partir en {t:?} ms ({why}), et la fenêtre d'avant revient : {}", describe(front())));
    finish(w.0 as isize);
    pause(500);

    let g = Game::start(Kind::Borderless)?;
    soon(3000, || g.is_front());
    pause(700);
    let up = begin();
    g.news();
    keys("a");
    let (t, why) = end();
    let n = g.news();
    check(up && t.is_some() && why == "une touche" && g.is_front() && !n.iter().any(|t| t == "touche 0x41"), &format!("une touche aussi, en {t:?} ms, sans atteindre le jeu dessous : {n:?}"));
    drop(g);
    pause(900);

    let up = begin();
    keys("win");
    let (t, _) = end();
    pause(900);
    check(up && t.is_some() && !ours() && !theirs(), &format!("la touche Windows le fait partir en {t:?} ms, sans ouvrir de menu"));
    tidy();
    check(open(), "elle ouvre le menu la fois d'après");
    tidy();
    for (what, f, data) in [("un clic", MOUSEEVENTF_LEFTDOWN, 0), ("la molette", MOUSEEVENTF_WHEEL, 120)] {
        let up = begin();
        button(f, data);
        pause(40);
        if data == 0 {
            button(MOUSEEVENTF_LEFTUP, 0);
        }
        let (t, why) = end();
        check(up && t.is_some() && why == "un clic", &format!("{what} aussi : {t:?} ms"));
    }
    let up = begin();
    let w = plain_window();
    let (t, why) = end();
    check(up && t.is_some() && why == "une autre fenêtre", &format!("une fenêtre qui passe devant aussi : {t:?} ms"));
    finish(w);
    pause(400);

    println!("--- il ne retient rien");
    let up = begin();
    let r = std::process::Command::new("powercfg").arg("/requests").output();
    let said = r.map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase()).unwrap_or_else(|e| e.to_string());
    info(&format!("demandes faites à Windows : {}", said.split_whitespace().collect::<Vec<_>>().join(" ")));
    check(up && said.contains("display") && !said.contains("glassdesk"), "il ne demande à Windows ni de garder l'écran allumé, ni de rester éveillé");
    economiseur::stop();
    end();

    println!("--- tout seul");
    let still = until(10, is_front).is_none();
    check(still, "éteint dans les réglages, il ne vient jamais de lui-même");
    shared.config.lock().rest = true;
    keys("maj");
    let t = until(16, || is_front() && state().contains("heure=true"));
    check(t.is_some_and(|t| t.as_secs_f32() > 5.0), &format!("allumé, il vient après un moment sans geste : {t:?}"));
    economiseur::stop();
    end();
    check(until(10, is_front).is_none(), "parti sans qu'on touche à rien, il ne revient pas aussitôt");
    let g = Game::start(Kind::Borderless)?;
    keys("maj");
    let no = until(13, is_front).is_none();
    check(no && g.is_front(), "jamais pendant un jeu");
    drop(g);
    pause(600);
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_DISPLAY_REQUIRED) };
    keys("maj");
    let no = until(13, is_front).is_none();
    unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    check(no, "ni pendant une vidéo, qui garde l'écran allumé");
    let t = until(8, is_front);
    check(t.is_some(), &format!("elle finie, il vient : {t:?}"));
    shared.config.lock().rest = false;
    economiseur::stop();
    end();

    println!("--- en grand, et d'une minute à l'autre");
    SHARP.store(true, Ordering::Relaxed);
    super::musique::size(1920, 1080);
    pause(3500);
    let up = begin();
    pause(1500);
    photo("87-ecran-de-veille-en-grand");
    // La minute d'après : un chiffre se fond dans le suivant.
    let t = until(64, || state().contains("fondu=0."));
    photo("88-un-chiffre-se-fond");
    pause(250);
    photo("89-un-chiffre-se-fond-encore");
    let whole = until(9, || state().contains("fondu=1.00"));
    check(up && t.is_some() && whole.is_some(), &format!("la minute change au bout de {t:?}, et le chiffre a fini de se fondre"));
    mouse_to(300, 300);
    end();
    SHARP.store(false, Ordering::Relaxed);
    super::musique::size(1024, 768);
    pause(2500);
    desk.close();
    Ok(())
}

/// Avec plusieurs écrans : l'heure sur le principal, le fond sur tous.
pub fn two() {
    unsafe {
        let _ = SetCursorPos(200, 300);
    }
    pause(400);
    let up = begin();
    let all: Vec<RECT> = crate::win::ecrans::all().iter().map(|e| e.all).collect();
    let mine: Vec<RECT> = covers().iter().map(|c| c.1).collect();
    pause(1500);
    photo("39-ecran-de-veille-sur-deux");
    check(up && all.len() == mine.len() && all.iter().all(|a| mine.contains(a)), &format!("l'écran de veille couvre les {} écrans : {mine:?}", all.len()));
    if let Some(r) = all.last() {
        unsafe {
            let _ = SetCursorPos((r.left + r.right) / 2, (r.top + r.bottom) / 2);
        }
    }
    let (t, why) = end();
    check(t.is_some(), &format!("la souris bouge sur l'autre écran : il s'en va de partout en {t:?} ms ({why})"));
}

/// L'écran s'éteint-il pendant qu'il est là ? Réglé sur une minute, le minimum de Windows.
fn sleeps() -> Result<()> {
    unsafe extern "system" fn on(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_POWERBROADCAST && w.0 as u32 == PBT_POWERSETTINGCHANGE {
            let s = &*(l.0 as *const POWERBROADCAST_SETTING);
            println!("        Windows : écran {}", ["éteint", "allumé", "assombri"][s.Data[0].min(2) as usize]);
            veille::SCREEN_ON.store(s.Data[0] != 0, Ordering::Relaxed);
        }
        DefWindowProcW(h, m, w, l)
    }
    std::thread::spawn(|| unsafe {
        let me = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on), hInstance: me.into(), lpszClassName: w!("GlassDeskCourant"), ..Default::default() });
        let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("GlassDeskCourant"), None, WS_POPUP, 0, 0, 0, 0, None, None, Some(me.into()), None).unwrap_or_default();
        let _ = RegisterPowerSettingNotification(HANDLE(h.0), &windows::Win32::System::SystemServices::GUID_CONSOLE_DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
    let set = |n: &str| drop(std::process::Command::new("powercfg").args(["/change", "monitor-timeout-ac", n]).status());
    let off = || !veille::SCREEN_ON.load(Ordering::Relaxed);
    // D'abord sans rien, pour savoir ce que cette machine sait faire.
    set("1");
    keys("maj");
    let alone = until(100, off);
    info(&format!("sans écran de veille, l'écran de cette machine s'éteint en {alone:?}"));
    keys("maj");
    until(5, || !off());
    let up = begin();
    let n = FRAMES.load(Ordering::Relaxed);
    let with = until(100, off);
    let drawn = FRAMES.load(Ordering::Relaxed) - n;
    pause(1500);
    let n = FRAMES.load(Ordering::Relaxed);
    pause(3000);
    let after = FRAMES.load(Ordering::Relaxed) - n;
    check(up && (with.is_some() || alone.is_none()), &format!("avec l'écran de veille, il s'éteint en {with:?} ({drawn} images entre-temps)"));
    if with.is_some() {
        check(after == 0 && economiseur::is_on(), &format!("éteint, plus rien n'est dessiné : {after} image"));
        keys("maj");
        let (t, why) = end();
        check(t.is_some(), &format!("une touche rallume l'écran, et l'écran de veille s'en va en {t:?} ms ({why})"));
    }
    set("0");
    Ok(())
}

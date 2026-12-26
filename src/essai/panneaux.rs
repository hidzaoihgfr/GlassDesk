//! Les notifications et le panneau de l'heure, sur un vrai Windows.
use super::menu::*;
use super::*;
use crate::win::panneaux;
use windows::core::{IInspectable, Interface, BSTR, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

const TREE: &str = "C:\\Users\\Public\\glassdesk-panneaux.txt";
const EVENTS: &str = "C:\\Users\\Public\\glassdesk-arbre-panneaux.txt";
/// Sous ce nom, l'essai envoie ses notifications.
const NAME: &str = "GlassDesk.Essai";

fn command(line: &str) -> String {
    use std::os::windows::process::CommandExt;
    let o = std::process::Command::new("cmd").raw_arg(format!("/c {line}")).output();
    o.map(|o| (String::from_utf8_lossy(&o.stdout).to_string() + &String::from_utf8_lossy(&o.stderr)).trim().to_string()).unwrap_or_default()
}
/// Envoie une notification, comme le ferait une application.
fn toast(title: &str, text: &str, more: &str) -> Result<()> {
    let d = XmlDocument::new()?;
    d.LoadXml(&HSTRING::from(format!("<toast><visual><binding template='ToastGeneric'><text>{title}</text><text>{text}</text></binding></visual>{more}</toast>")))?;
    ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(NAME))?.Show(&ToastNotification::CreateToastNotification(&d)?)?;
    Ok(())
}

/// Des fichiers où ce programme, enfermé, a le droit d'écrire.
fn ready_files() {
    for f in [TREE, EVENTS] {
        let _ = std::fs::write(f, "");
        command(&format!("icacls {f} /grant *S-1-15-2-1:(M) *S-1-15-2-2:(M) *S-1-1-0:(M)"));
    }
}

/// De quoi envoyer des notifications sous un nom, et un écran sans l'avertissement que ces machines affichent sur leur mémoire.
fn ready() {
    command(&format!("reg add HKCU\\Software\\Classes\\AppUserModelId\\{NAME} /v DisplayName /d Messages /f"));
    kill(&["wsl.exe"]);
    tidy();
    if let Ok(h) = unsafe { FindWindowW(w!("#32770"), w!("System Properties")) } {
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    ready_files();
}

fn uia() -> Result<IUIAutomation> {
    Ok(unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_ALL)? })
}
/// Les fenêtres de ce programme de Windows qui se voient. Windows ne les compte pas parmi les autres.
fn windows() -> Vec<HWND> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    let (mut v, mut last) = (vec![], None);
    for _ in 0..200 {
        let Some(h) = unsafe { FindWindowExW(None, last, w!("Windows.UI.Core.CoreWindow"), None) }.ok().filter(|h| !h.is_invalid()) else { break };
        let mut hidden = 0u32;
        let _ = unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as *mut _, 4) };
        if hidden == 0 && unsafe { IsWindowVisible(h) }.as_bool() && describe(h).starts_with("ShellExperienceHost.exe") {
            v.push(h);
        }
        last = Some(h);
    }
    v
}
/// Tout ce qu'on peut presser dans cette fenêtre : nom, identifiant et place.
fn buttons(h: HWND) -> Vec<(String, String, RECT, IUIAutomationElement)> {
    let go = || -> Result<Vec<_>> {
        let a = uia()?;
        let mut v = vec![];
        unsafe {
            let all = a.ElementFromHandle(h)?.FindAll(TreeScope_Descendants, &a.CreateTrueCondition()?)?;
            for i in 0..all.Length()? {
                let e = all.GetElement(i)?;
                let (name, id) = (e.CurrentName().unwrap_or_default().to_string(), e.CurrentAutomationId().unwrap_or_default().to_string());
                v.push((name, id, e.CurrentBoundingRectangle().unwrap_or_default(), e));
            }
        }
        Ok(v)
    };
    go().unwrap_or_default()
}

pub fn run(part: &str) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if part == "attache" {
        // Avec les droits de tout le monde, lancé par l'essai lui-même.
        let l = crate::win::barre::library()?;
        let t = Instant::now();
        let r = panneaux::host().context("pas de programme").and_then(|p| crate::win::barre::attach(p, &l, "1"));
        println!("attache | {r:?} en {:?}", t.elapsed());
        return Ok(());
    }
    match part {
        "sonde" => probe(),
        "eveil" => waking(),
        "secours" => rescue(),
        _ => glass(),
    }
}

// ---------------- Le verre ----------------

/// La fenêtre du panneau, et celle des notifications qui arrivent. Leur nom dépend de la langue : c'est leur taille qui les distingue.
fn place(h: HWND) -> RECT {
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    r
}
fn open_panel() -> Option<Duration> {
    if !windows().is_empty() {
        keys("esc");
        until(3, || windows().is_empty());
    }
    keys("win+n");
    let t = until(6, || !windows().is_empty());
    pause(1500);
    t
}
fn close_panel() {
    keys("esc");
    until(4, || windows().is_empty());
    pause(500);
}
/// « Ne pas déranger » est allumé sur ces machines : aucune notification ne se montrerait.
fn loud() -> bool {
    open_panel();
    let mut ok = false;
    for h in windows() {
        for (name, id, _, e) in buttons(h) {
            if !id.contains("DoNotDisturb") && !name.to_lowercase().contains("do not disturb") {
                continue;
            }
            let Ok(t) = unsafe { e.GetCurrentPattern(UIA_TogglePatternId) }.and_then(|p| p.cast::<IUIAutomationTogglePattern>()) else { continue };
            unsafe {
                if t.CurrentToggleState() == Ok(ToggleState_On) {
                    let _ = t.Toggle();
                    pause(700);
                }
                ok |= t.CurrentToggleState() == Ok(ToggleState_Off);
            }
        }
    }
    close_panel();
    ok
}
/// Une notification, et le temps qu'elle met à se montrer. Sur ces machines, le service de Windows qui les distribue tombe quand on
/// touche à « Ne pas déranger », puis revient : il faut parfois la renvoyer.
fn show_toast(title: &str, text: &str, more: &str) -> Option<Duration> {
    let mut t = None;
    for _ in 0..4 {
        if let Err(e) = toast(title, text, more) {
            info(&format!("envoi : {e:#}"));
        }
        t = until(6, || !windows().is_empty());
        if t.is_some() {
            break;
        }
    }
    pause(1100);
    t
}
/// La couleur moyenne d'un endroit de l'écran, et son écart avec ce qu'il y avait avant.
fn mean(i: &image::RgbImage, r: RECT) -> [f32; 3] {
    let (mut s, mut n) = ([0.0f32; 3], 0.0);
    for y in (r.top.max(0)..r.bottom.min(i.height() as i32)).step_by(3) {
        for x in (r.left.max(0)..r.right.min(i.width() as i32)).step_by(3) {
            i.get_pixel(x as u32, y as u32).0.iter().zip(&mut s).for_each(|(v, s)| *s += *v as f32);
            n += 1.0;
        }
    }
    s.map(|v| v / f32::max(n, 1.0))
}
/// La clarté du liseré, tout en haut d'une plaque qui commence là : le nôtre brille, avec ou sans flou, celui de Windows se voit à peine.
fn rim(i: &image::RgbImage, left: i32, top: i32) -> f32 {
    let clear = |x: i32, y: i32| i.get_pixel_checked(x as u32, y as u32).map_or(0.0, |p| p.0.iter().map(|v| *v as f32).sum::<f32>() / 3.0);
    (left + 50..left + 150).map(|x| f32::max(clear(x, top), clear(x, top + 1))).sum::<f32>() / 100.0
}
/// Les plaques, dans leurs fenêtres : la liste, une notification, et le calendrier replié.
fn list_rim(i: &image::RgbImage, r: RECT) -> f32 {
    rim(i, r.left + 12, r.top + 8)
}
fn toast_rim(i: &image::RgbImage, r: RECT) -> f32 {
    rim(i, r.left + 16, r.top + 12)
}
fn card_rim(i: &image::RgbImage) -> f32 {
    rim(i, i.width() as i32 - 348, i.height() as i32 - 160)
}
/// Le nôtre, plutôt que celui de Windows ?
fn shines(ours: f32, theirs: f32) -> bool {
    ours > 105.0 && ours > theirs + 30.0
}
fn dressed() -> bool {
    unsafe { FindWindowExW(Some(HWND_MESSAGE), None, w!("GlassDeskPanneaux1"), None) }.is_ok_and(|h| !h.is_invalid())
}

fn glass() -> Result<()> {
    ready();
    // Ceux de Windows, pour comparer.
    let ok = loud();
    check(ok, "« Ne pas déranger » est éteint");
    let bare = photo("110-bureau");
    let t = show_toast("Emma", "On se retrouve à 20 h devant le cinéma ?", "");
    let spot = windows().into_iter().map(place).next().unwrap_or_default();
    let theirs_toast = photo("111-notification-de-windows");
    until(12, || windows().is_empty());
    open_panel();
    let list = windows().into_iter().map(place).next().unwrap_or_default();
    let theirs_panel = photo("112-panneau-de-windows");
    close_panel();
    info(&format!("panneau {list:?}, notification {spot:?} en {t:?}"));

    let shared = settings(Look::Island, true);
    shared.config.lock().toasts = true;
    let desk = Desk::start(shared.clone());
    let host = panneaux::host();
    open_panel();
    check(dressed(), &format!("GlassDesk y est entré, programme {host:?}"));
    let i = photo("113-panneau-en-verre");
    let (a, b, c) = (mean(&bare, list), mean(&theirs_panel, list), mean(&i, list));
    let (x, y) = (list_rim(&theirs_panel, list), list_rim(&i, list));
    check(shines(y, x), &format!("le panneau est en verre : bureau {a:.0?}, celui de Windows {b:.0?}, le nôtre {c:.0?}, liseré {x:.0} puis {y:.0}"));
    let (x, y) = (card_rim(&theirs_panel), card_rim(&i));
    check(shines(y, x), &format!("le calendrier aussi : liseré {x:.0} puis {y:.0}"));
    close_panel();
    for (n, (title, text, more)) in [("Emma", "On se retrouve à 20 h devant le cinéma ?", ""), ("Lucas", "Regarde ce que j'ai trouvé pour ce soir !", "<actions><action content='Répondre' arguments='a'/><action content='Plus tard' arguments='b'/></actions>"), ("Banque", "Votre code est 123 456. Ne le donnez à personne, même à quelqu'un qui dit appeler de la banque.", "")].into_iter().enumerate() {
        let t = show_toast(title, text, more);
        let i = photo(&format!("114-notification-{n}"));
        if n == 0 {
            let (a, b, c) = (mean(&bare, spot), mean(&theirs_toast, spot), mean(&i, spot));
            let (x, y) = (toast_rim(&theirs_toast, spot), toast_rim(&i, spot));
            check(t.is_some() && shines(y, x), &format!("une notification est en verre, en {t:?} : bureau {a:.0?}, celle de Windows {b:.0?}, la nôtre {c:.0?}, liseré {x:.0} puis {y:.0}"));
        }
        until(12, || windows().is_empty());
    }
    open_panel();
    photo("115-panneau-rempli");
    dump("rempli");
    // La souris passe dessus : la lumière la suit.
    mouse_to(list.left + 120, list.top + 150);
    pause(300);
    mouse_to(list.left + 160, list.top + 170);
    pause(900);
    photo("116-sous-la-souris");
    // Le calendrier entier, puis replié comme avant.
    let fold = || {
        for h in windows() {
            if let Some((.., e)) = buttons(h).into_iter().find(|b| b.1 == "ExpandCollapseButton") {
                let _ = unsafe { e.GetCurrentPattern(UIA_InvokePatternId) }.and_then(|p| p.cast::<IUIAutomationInvokePattern>()).and_then(|p| unsafe { p.Invoke() });
            }
        }
        pause(1200);
    };
    fold();
    photo("120-calendrier-entier");
    dump("calendrier");
    fold();
    close_panel();

    // L'interrupteur, puis GlassDesk fermé : ceux de Windows reviennent.
    let same = |name: &str, what: &str| {
        open_panel();
        let i = photo(name);
        let c = mean(&i, RECT { bottom: list.top + 60, ..list });
        let b = mean(&theirs_panel, RECT { bottom: list.top + 60, ..list });
        close_panel();
        check(apart(c, b) < 5.0 && !shines(list_rim(&i, list), 0.0) && !shines(card_rim(&i), 0.0), &format!("{what} : celui de Windows revient, {b:.0?} et {c:.0?}, liseré {:.0}", list_rim(&i, list)));
    };
    shared.config.lock().toasts = false;
    desk.dress();
    pause(1500);
    same("117-interrupteur-eteint", "interrupteur éteint");
    shared.config.lock().toasts = true;
    desk.dress();
    pause(1500);
    open_panel();
    let c = list_rim(&photo("118-rallume"), list);
    check(shines(c, list_rim(&theirs_panel, list)), &format!("rallumé, le verre revient : liseré {c:.0}"));
    close_panel();
    desk.close();
    pause(1200);
    same("119-glassdesk-ferme", "GlassDesk fermé");
    check(panneaux::host() == host, &format!("le programme de Windows n'est jamais tombé : {host:?}, puis {:?}", panneaux::host()));
    Ok(())
}

// ---------------- Le réveil ----------------

/// Ce que Windows annonce des fenêtres de ce programme.
static HEARD: parking_lot::Mutex<Vec<(Instant, u32, String)>> = parking_lot::Mutex::new(vec![]);
unsafe extern "system" fn hear(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object != OBJID_WINDOW.0 {
        return;
    }
    let mut c = [0u16; 64];
    GetClassNameW(h, &mut c);
    if win::text(&c) == "Windows.UI.Core.CoreWindow" {
        let now = Instant::now();
        HEARD.lock().push((now, event, describe(h)));
    }
}
/// Ce programme dort-il ?
fn asleep() -> bool {
    let t = command("powershell -NoProfile -Command \"$t = (Get-Process ShellExperienceHost).Threads; $t.Count; ($t | Where-Object WaitReason -eq Suspended).Count\"");
    let n: Vec<u32> = t.split_whitespace().filter_map(|n| n.parse().ok()).collect();
    matches!(n[..], [all, still] if all > 0 && all == still)
}
/// Regarde d'aussi près que possible ce qui se passe après ce geste : quand la fenêtre se montre, quand GlassDesk l'habille.
fn closely(name: &str, act: impl Fn()) {
    HEARD.lock().clear();
    let from = Instant::now();
    act();
    let (mut seen, mut ours, mut shots) = (None, None, vec![]);
    while from.elapsed() < Duration::from_millis(if seen.is_some() { 6000 } else { 9000 }) {
        if seen.is_none() && !windows().is_empty() {
            seen = Some(from.elapsed());
        }
        if ours.is_none() && dressed() {
            ours = Some(from.elapsed());
        }
        if let Some(s) = seen {
            // Des photos rapprochées pendant qu'elle arrive.
            if shots.len() < 14 {
                shots.push((from.elapsed(), screen()));
            } else if ours.is_some() || from.elapsed() > s + Duration::from_secs(3) {
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    info(&format!("{name} : montré en {seen:?}, habillé en {ours:?}"));
    for (t, e, w) in HEARD.lock().iter().filter(|(t, ..)| *t >= from) {
        println!("réveil | {name} +{:.0?} {e:#06x} {w}", t.duration_since(from));
    }
    let _ = std::fs::create_dir_all("essai");
    // Côte à côte, en petit : le coin en bas à droite, là où tout se passe.
    let (w, h) = (300u32, 560u32);
    let mut strip = image::RgbImage::new((w + 4) * shots.len().max(1) as u32, h);
    for (n, (t, i)) in shots.iter().enumerate() {
        println!("réveil | {name}, photo {n} à {t:.0?}");
        let (x, y) = (i.width().saturating_sub(400), i.height().saturating_sub(746));
        let part = image::imageops::crop_imm(i, x, y, 400.min(i.width()), 746.min(i.height())).to_image();
        image::imageops::replace(&mut strip, &image::imageops::resize(&part, w, h, image::imageops::FilterType::Triangle), (n as u32 * (w + 4)) as i64, 0);
    }
    if let Ok(f) = std::fs::File::create(format!("essai/{name}.jpg")) {
        let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(f, 80).encode_image(&strip);
    }
    pause(1200);
    photo(&format!("{name}-ensuite"));
}

/// Endormi, ou pas encore lancé : GlassDesk doit l'habiller à son réveil, sans qu'on voie celui de Windows.
fn waking() -> Result<()> {
    ready();
    let ok = loud();
    check(ok, "« Ne pas déranger » est éteint");
    std::thread::spawn(|| unsafe {
        let _hooks = [(1u32, 0x7fffu32), (0x8000, 0x8003), (0x8017, 0x8018)].map(|(a, b)| SetWinEventHook(a, b, None, Some(hear), 0, 0, WINEVENT_OUTOFCONTEXT));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = DispatchMessageW(&m);
        }
    });
    let t = show_toast("Emma", "On se retrouve à 20 h devant le cinéma ?", "");
    info(&format!("notification de Windows en {t:?}"));
    until(12, || windows().is_empty());

    // Y entrer pendant qu'il dort.
    let t = until(50, asleep);
    info(&format!("endormi en {t:?}"));
    let l = crate::win::barre::library()?;
    panneaux::share(&l)?;
    if let Some(p) = panneaux::host() {
        let t = Instant::now();
        let r = crate::win::barre::attach(p, &l, "0,0");
        info(&format!("y entrer pendant qu'il dort : {r:?} en {:?}", t.elapsed()));
    }

    // GlassDesk attend son réveil.
    let shared = settings(Look::Island, true);
    shared.config.lock().toasts = true;
    let desk = Desk::start(shared.clone());
    pause(9000);
    let t = until(30, asleep);
    info(&format!("GlassDesk ouvert, il dort toujours : {t:?}, habillé {}", dressed()));
    closely("130-reveil-panneau", || keys("win+n"));
    check(dressed(), "réveillé par le panneau, il est habillé");
    close_panel();

    // Fermé d'un coup : Windows le relance pour la prochaine notification.
    kill(&["ShellExperienceHost.exe"]);
    pause(2500);
    info(&format!("arrêté : {:?}", panneaux::host()));
    closely("131-relance-notification", || drop(toast("Lucas", "Regarde ce que j'ai trouvé pour ce soir !", "")));
    if !dressed() {
        closely("132-relance-notification", || drop(toast("Lucas", "Regarde ce que j'ai trouvé pour ce soir !", "")));
    }
    check(dressed(), "relancé par une notification, il est habillé");
    until(12, || windows().is_empty());
    kill(&["ShellExperienceHost.exe"]);
    pause(2500);
    closely("133-relance-panneau", || keys("win+n"));
    check(dressed(), "relancé par le panneau, il est habillé");
    close_panel();
    // La fois d'après, il est déjà habillé.
    let t = until(50, asleep);
    info(&format!("rendormi en {t:?}"));
    closely("134-deja-habille", || drop(toast("Emma", "J'arrive dans dix minutes.", "")));
    until(12, || windows().is_empty());
    desk.close();
    Ok(())
}

// ---------------- Tout ce qui peut mal tourner ----------------

/// Le calendrier, toujours au même endroit : de quoi savoir si c'est le nôtre ou celui de Windows.
fn card(i: &image::RgbImage) -> [f32; 3] {
    let (w, h) = (i.width() as i32, i.height() as i32);
    mean(i, RECT { left: w - 340, top: h - 155, right: w - 20, bottom: h - 65 })
}
/// Ouvre le panneau, le prend en photo, et le referme si besoin. Renvoie son liseré et sa couleur.
fn look(name: &str, close: bool) -> (f32, [f32; 3]) {
    open_panel();
    let i = photo(name);
    if close {
        close_panel();
    }
    (card_rim(&i), card(&i))
}
/// Mémoire de ce programme, en Mo.
fn weight() -> i64 {
    command("powershell -NoProfile -Command \"[int]((Get-Process ShellExperienceHost).PrivateMemorySize64 / 1MB)\"").trim().parse().unwrap_or_default()
}
/// Windows en clair, ou en sombre.
fn bright(on: bool) {
    for k in ["SystemUsesLightTheme", "AppsUseLightTheme"] {
        command(&format!("reg add HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize /v {k} /t REG_DWORD /d {} /f", on as u8));
    }
    let what = win::wide("ImmersiveColorSet");
    let _ = unsafe { SendMessageTimeoutW(HWND_BROADCAST, WM_SETTINGCHANGE, WPARAM(0), LPARAM(what.as_ptr() as isize), SMTO_ABORTIFHUNG, 800, None) };
    pause(2500);
}
fn rescue() -> Result<()> {
    ready();
    let ok = loud();
    check(ok, "« Ne pas déranger » est éteint");
    show_toast("Emma", "On se retrouve à 20 h devant le cinéma ?", "");
    until(12, || windows().is_empty());
    let (theirs, plain) = look("140-celui-de-windows", true);
    let ours = |c: f32| shines(c, theirs);
    let first = panneaux::host();

    let all = ToastNotificationManager::History()?;
    let flood = |n: usize| {
        let mut seen = 0;
        for i in 0..n {
            let _ = toast(["Emma", "Lucas", "Banque"][i % 3], &format!("Message numéro {i}"), if i % 2 == 1 { "<actions><action content='Répondre' arguments='a'/></actions>" } else { "" });
            seen += until(4, || !windows().is_empty()).is_some() as usize;
            pause(500);
            let _ = all.ClearWithId(&HSTRING::from(NAME));
            until(4, || windows().is_empty());
        }
        seen
    };
    // Combien ce programme grossit de lui-même, sans GlassDesk.
    flood(4);
    let m = weight();
    flood(16);
    let alone = weight() - m;

    println!("--- arrêté net");
    let other = || std::process::Command::new(std::env::current_exe()?).arg("--essai-menu-seul").stdout(std::process::Stdio::null()).spawn();
    let mut p = other()?;
    pause(7000);
    let a = look("141-un-autre-glassdesk", false).0;
    let _ = p.kill();
    let _ = p.wait();
    pause(1500);
    let b = card_rim(&photo("142-arrete-net-panneau-ouvert"));
    close_panel();
    check(ours(a) && !ours(b), &format!("arrêté net, panneau ouvert : liseré {theirs:.0} chez Windows, {a:.0} chez nous, puis {b:.0}"));
    let mut p = other()?;
    pause(7000);
    let a = look("143-relance", true).0;
    let t = until(50, asleep);
    let _ = p.kill();
    let _ = p.wait();
    pause(1000);
    let b = look("144-arrete-net-endormi", true).0;
    check(ours(a) && !ours(b), &format!("arrêté net pendant qu'il dort ({t:?}) : le nôtre {a:.0?}, puis {b:.0?}"));

    println!("--- beaucoup de notifications");
    let shared = settings(Look::Island, true);
    shared.config.lock().toasts = true;
    let desk = Desk::start(shared.clone());
    pause(4000);
    let a = look("145-de-nouveau", true).0;
    check(ours(a), &format!("un autre GlassDesk le reprend : {a:.0?}"));
    flood(4);
    let (m, before) = (weight(), Instant::now());
    let n = flood(16);
    let (after, t) = (weight(), before.elapsed());
    check(n >= 14 && m > 0 && after < m + alone.max(0) + 12, &format!("{n} notifications montrées en {t:.0?} : {m} Mo, puis {after}. Sans GlassDesk, il prend {alone} Mo de plus"));

    println!("--- cède sa place");
    let mut last = None;
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, w!("GlassDeskPanneaux1"), None) } {
        if h.is_invalid() {
            break;
        }
        let _ = unsafe { PostMessageW(Some(h), WM_APP + 3, WPARAM(0), LPARAM(0)) };
        last = Some(h);
    }
    open_panel();
    let c = card_rim(&photo("146-place-cedee"));
    close_panel();
    info(&format!("place cédée, puis reprise : {}, liseré {c:.0}", dressed()));
    pause(1000);
    let c = look("147-place-reprise", true).0;
    check(ours(c), &format!("la place cédée se reprend : {c:.0?}"));

    println!("--- Windows en clair");
    bright(true);
    let light = |c: [f32; 3]| c.iter().sum::<f32>() / 3.0;
    let (r, c) = look("148-windows-en-clair", true);
    show_toast("Emma", "On se retrouve à 20 h devant le cinéma ?", "<actions><action content='Répondre' arguments='a'/><action content='Plus tard' arguments='b'/></actions>");
    photo("149-notification-windows-en-clair");
    until(12, || windows().is_empty());
    shared.config.lock().toasts = false;
    desk.dress();
    pause(1500);
    let (_, w) = look("150-celui-de-windows-en-clair", true);
    check(ours(r) && light(c) < 130.0 && light(w) > 180.0, &format!("Windows en clair, le verre reste sombre : {c:.0?}, celui de Windows {w:.0?}"));
    bright(false);
    let (r, w) = look("151-de-nouveau-en-sombre", true);
    check(!ours(r) && apart(w, plain) < 5.0, &format!("de nouveau en sombre, celui de Windows est intact : {plain:.0?} et {w:.0?}"));
    desk.close();
    check(first.is_some() && panneaux::host() == first, &format!("le programme de Windows n'est jamais tombé : {first:?}, puis {:?}", panneaux::host()));
    Ok(())
}

/// Avec deux écrans, chacun sa barre : le panneau et les notifications sont en verre, où que Windows les montre.
pub fn two() {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    command(&format!("reg add HKCU\\Software\\Classes\\AppUserModelId\\{NAME} /v DisplayName /d Messages /f"));
    let ok = loud();
    // Les photos commencent au coin du premier des écrans.
    let (x, y) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
    let spot = || windows().into_iter().map(place).next().map(|r| RECT { left: r.left - x, top: r.top - y, right: r.right - x, bottom: r.bottom - y });
    let t = show_toast("Emma", "On se retrouve à 20 h devant le cinéma ?", "");
    let (i, r) = (photo("152-deux-ecrans-notification"), spot());
    let r = r.map(|r| toast_rim(&i, r));
    check(ok && r.is_some_and(|r| shines(r, 0.0)), &format!("deux écrans : une notification en verre, en {t:?}, liseré {r:.0?}"));
    until(12, || windows().is_empty());
    open_panel();
    let (i, r) = (photo("153-deux-ecrans-panneau"), spot());
    let r = r.map(|r| list_rim(&i, r));
    check(r.is_some_and(|r| shines(r, 0.0)), &format!("deux écrans : le panneau en verre, liseré {r:.0?}"));
    close_panel();
    // L'heure de l'autre barre : selon les versions, Windows y ouvre le panneau, ou rien.
    let mut b = RECT::default();
    if let Ok(h) = unsafe { FindWindowW(w!("Shell_SecondaryTrayWnd"), None) } {
        let _ = unsafe { GetWindowRect(h, &mut b) };
        click(b.right - 50, (b.top + b.bottom) / 2, false);
        let t = until(3, || !windows().is_empty());
        pause(1200);
        let (i, r) = (photo("154-heure-du-deuxieme"), spot());
        info(&format!("un clic sur l'heure du deuxième écran : {t:?}, {r:?}, liseré {:.0?}", r.map(|r| list_rim(&i, r))));
        close_panel();
    }
    let _ = ToastNotificationManager::History().and_then(|h| h.ClearWithId(&HSTRING::from(NAME)));
}

fn list(what: &str) {
    let place = |h: HWND| {
        let mut r = RECT::default();
        let _ = unsafe { GetWindowRect(h, &mut r) };
        format!("{} en {},{} {}x{}", describe(h), r.left, r.top, r.right - r.left, r.bottom - r.top)
    };
    println!("sonde | {what} : programme {:?}, {}", panneaux::host(), windows().into_iter().map(place).collect::<Vec<_>>().join(" | "));
}
fn panel(name: &str) {
    keys("win+n");
    let t = until(6, || !windows().is_empty());
    pause(1800);
    photo(name);
    list(&format!("panneau en {t:?}"));
}
fn dump(what: &str) {
    let _ = std::fs::write(TREE, "");
    let mut n = 0;
    let mut last = None;
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, w!("GlassDeskPanneaux1"), None) } {
        if h.is_invalid() || n > 20 {
            break;
        }
        let mut r = 0usize;
        let ok = unsafe { SendMessageTimeoutW(h, WM_APP + 30, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 3000, Some(&mut r)) };
        println!("sonde | {what}, fil {n} : réponse {r}, {}", ok.0);
        n += 1;
        last = Some(h);
    }
    for l in std::fs::read_to_string(TREE).unwrap_or_default().lines() {
        println!("{what} | {l}");
    }
}

fn probe() -> Result<()> {
    println!("sonde | Windows {}", command("ver"));
    println!("sonde | {}", command("reg query \"HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\" /v UBR").replace("\r\n", " "));
    println!("sonde | programme : {:?}", panneaux::host());
    command(&format!("reg add HKCU\\Software\\Classes\\AppUserModelId\\{NAME} /v DisplayName /d \"Messages\" /f"));
    kill(&["wsl.exe"]);
    tidy();

    // Ceux de Windows, tels quels.
    panel("100-panneau-de-windows");
    for h in windows() {
        println!("sonde | fenêtre {}", describe(h));
        for (name, id, r, _) in buttons(h) {
            println!("sonde |   « {name} » #{id} {},{} {}x{}", r.left, r.top, r.right - r.left, r.bottom - r.top);
        }
        // « Ne pas déranger » est allumé sur ces machines : aucune notification ne se montrerait.
        for (name, id, _, e) in buttons(h).into_iter().filter(|b| b.1.contains("DoNotDisturb") || b.0.to_lowercase().contains("do not disturb")) {
            let t = unsafe { e.GetCurrentPattern(UIA_TogglePatternId) }.and_then(|p| p.cast::<IUIAutomationTogglePattern>());
            let on = t.as_ref().ok().and_then(|t| unsafe { t.CurrentToggleState() }.ok());
            println!("sonde | ne pas déranger : « {name} » #{id}, {on:?}");
            if on == Some(ToggleState_On) {
                let _ = t.map(|t| unsafe { t.Toggle() });
                pause(900);
            }
        }
    }
    photo("101-panneau-derangeable");
    keys("esc");
    pause(900);
    println!("sonde | envoyée : {:?}", toast("Emma", "On se retrouve à 20 h devant le cinéma ?", ""));
    pause(1600);
    photo("102-notification-de-windows");
    list("notification");
    pause(7000);

    // Y entrer : d'abord avec les droits de tout le monde, puis avec les nôtres.
    ready_files();
    let l = crate::win::barre::library()?;
    println!("sonde | partagée : {:?}", panneaux::share(&l));
    println!("sonde | {}", command(&format!("icacls \"{}\"", l.display())).replace("\r\n", " "));
    println!("sonde | programme : {:?}", panneaux::host());
    let out = "C:\\Users\\Public\\glassdesk-modeste.txt";
    let _ = std::fs::write(out, "");
    command(&format!("icacls {out} /grant *S-1-1-0:(M)"));
    // Lancé depuis un panneau ouvert, ce programme ne dort pas.
    panel("103-avant-d-entrer");
    super::bascule::low(&format!("cmd /c \"\"{}\" --essai-notifs attache > {out}\"", std::env::current_exe()?.display()))?;
    until(20, || std::fs::read_to_string(out).is_ok_and(|t| t.contains("attache |")));
    println!("sonde | avec les droits de tout le monde : {}", std::fs::read_to_string(out).unwrap_or_default().trim());
    let inside = || unsafe { FindWindowExW(Some(HWND_MESSAGE), None, w!("GlassDeskPanneaux1"), None) }.is_ok_and(|h| !h.is_invalid());
    let t = until(4, inside);
    println!("sonde | dedans : {t:?}");
    if t.is_none() {
        let t = Instant::now();
        let r = panneaux::host().context("pas de programme").and_then(|p| crate::win::barre::attach(p, &l, "1"));
        println!("sonde | avec les droits d'un administrateur : {r:?} en {:?}, dedans {:?}", t.elapsed(), until(4, inside));
    }
    pause(600);
    dump("panneau");
    keys("esc");
    pause(1000);
    for i in 0..3 {
        println!("sonde | envoyée : {:?}", toast(["Emma", "Lucas", "Banque"][i], ["On se retrouve à 20 h ?", "Regarde ça !", "Votre code est 123 456"][i], if i == 1 { "<actions><action content='Répondre' arguments='a'/><action content='Plus tard' arguments='b'/></actions>" } else { "" }));
        pause(1500);
        photo(&format!("104-notification-{i}"));
        if i < 2 {
            dump(&format!("notification{i}"));
        }
        pause(6500);
    }
    panel("105-panneau-rempli");
    dump("rempli");
    keys("esc");
    // Endormi, répond-il encore ?
    pause(15000);
    println!("sonde | endormi : {}", command("powershell -NoProfile -Command \"(Get-Process ShellExperienceHost).Threads | Group-Object ThreadState, WaitReason | ForEach-Object { $_.Name + ' ' + $_.Count }\"").replace("\r\n", " / "));
    let t = Instant::now();
    dump("endormi");
    println!("sonde | demandé pendant son sommeil : {:?}", t.elapsed());
    let events = std::fs::read_to_string(EVENTS).unwrap_or_default();
    println!("sonde | {} lignes d'événements", events.lines().count());
    for l in events.lines().filter(|l| ["Toast", "NotificationCenter", "CalendarCenter", "Opaque", "Reveal", "FocusGrid"].iter().any(|k| l.contains(k))).take(200) {
        println!("événement | {l}");
    }
    println!("sonde | programme : {:?}", panneaux::host());
    let _ = (BSTR::new(), None::<IInspectable>);
    Ok(())
}

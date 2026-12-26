//! Les notifications et le panneau de l'heure, sur un vrai Windows.
use super::menu::*;
use super::*;
use crate::win::panneaux;
use windows::core::{Interface, HSTRING};
use windows::Data::Xml::Dom::XmlDocument;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;
use windows::UI::Notifications::{ToastNotification, ToastNotificationManager};

const TREE: &str = "C:\\Users\\Public\\glassdesk-panneaux.txt";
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

/// De quoi envoyer des notifications sous un nom, et un écran sans l'avertissement que ces machines affichent sur leur mémoire.
fn ready() {
    command(&format!("reg add HKCU\\Software\\Classes\\AppUserModelId\\{NAME} /v DisplayName /d Messages /f"));
    kill(&["wsl.exe"]);
    tidy();
    if let Ok(h) = unsafe { FindWindowW(w!("#32770"), w!("System Properties")) } {
        let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    // Un fichier où ce programme, enfermé, a le droit d'écrire.
    let _ = std::fs::write(TREE, "");
    command(&format!("icacls {TREE} /grant *S-1-15-2-1:(M) *S-1-15-2-2:(M)"));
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
    match part {
        "eveil" => waking(),
        "secours" => rescue(),
        "rapide" => quick(),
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
/// « Ne pas déranger » est allumé sur ces machines : aucune notification ne se montrerait. Le panneau à peine ouvert ne répond pas
/// toujours du premier coup.
fn loud() -> bool {
    (0..4).any(|_| hush_off())
}
fn hush_off() -> bool {
    let shown = open_panel();
    let (mut ok, mut seen) = (false, vec![]);
    for h in windows() {
        let all = buttons(h);
        seen.push(format!("{} éléments", all.len()));
        for (name, id, _, e) in all {
            if !id.contains("DoNotDisturb") && !name.to_lowercase().contains("do not disturb") {
                continue;
            }
            let Ok(t) = unsafe { e.GetCurrentPattern(UIA_TogglePatternId) }.and_then(|p| p.cast::<IUIAutomationTogglePattern>()) else { continue };
            unsafe {
                let before = t.CurrentToggleState();
                if before == Ok(ToggleState_On) {
                    let _ = t.Toggle();
                    until(3, || t.CurrentToggleState() == Ok(ToggleState_Off));
                    pause(400);
                }
                let after = t.CurrentToggleState();
                ok |= after == Ok(ToggleState_Off);
                seen.push(format!("« {name} » {before:?} puis {after:?}"));
            }
        }
    }
    close_panel();
    if !ok {
        info(&format!("« Ne pas déranger » résiste : panneau en {shown:?}, {}", seen.join(", ")));
    }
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
/// La clarté du liseré, en haut à gauche d'une plaque qui commence là : le nôtre y brille, avec ou sans flou, celui de Windows se voit
/// à peine.
fn rim(i: &image::RgbImage, left: i32, top: i32) -> f32 {
    let clear = |x: i32, y: i32| i.get_pixel_checked(x as u32, y as u32).map_or(0.0, |p| p.0.iter().map(|v| *v as f32).sum::<f32>() / 3.0);
    (left + 18..left + 48).map(|x| f32::max(clear(x, top), clear(x, top + 1))).sum::<f32>() / 30.0
}
/// Les plaques, dans leurs fenêtres : la liste, une notification avec une seule ligne de texte, et le calendrier replié.
fn list_rim(i: &image::RgbImage, r: RECT) -> f32 {
    rim(i, r.left + 12, r.top + 8)
}
fn toast_rim(i: &image::RgbImage, r: RECT) -> f32 {
    rim(i, r.left + 16, r.bottom - 122)
}
fn card_rim(i: &image::RgbImage, r: RECT) -> f32 {
    rim(i, r.left + 12, r.bottom - 112)
}
/// Le nôtre, plutôt que celui de Windows ?
fn shines(ours: f32, theirs: f32) -> bool {
    ours > 110.0 && ours > theirs + 30.0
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
    let (x, y) = (card_rim(&theirs_panel, list), card_rim(&i, list));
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
    // La souris passe dessus : la lumière la suit, puis s'éteint, même si tout se referme sous elle.
    let away = || mouse_to(300, 420);
    let around = |i: &image::RgbImage, x: i32, y: i32| mean(i, RECT { left: x - 40, top: y - 30, right: x + 40, bottom: y + 30 });
    let bright = |c: [f32; 3]| c.iter().sum::<f32>() / 3.0;
    away();
    open_panel();
    let i = photo("115-panneau-rempli");
    dump("rempli");
    let (x, y) = (list.left + 160, list.top + 190);
    mouse_to(x - 40, y - 20);
    pause(300);
    mouse_to(x, y);
    pause(900);
    let (dark, lit) = (bright(around(&i, x, y)), bright(around(&photo("116-sous-la-souris"), x, y)));
    close_panel();
    away();
    open_panel();
    let after = bright(around(&photo("121-souris-partie"), x, y));
    check(lit > dark + 15.0 && (after - dark).abs() < 7.0, &format!("la lumière suit la souris, puis s'éteint : {dark:.0}, {lit:.0}, puis {after:.0}"));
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
    // Le bouton qui les efface toutes : le panneau rétrécit, le verre aussi.
    for h in windows() {
        if let Some((.., e)) = buttons(h).into_iter().find(|b| b.1 == "ClearAllButton" || b.1 == "ClearAll") {
            let _ = unsafe { e.GetCurrentPattern(UIA_InvokePatternId) }.and_then(|p| p.cast::<IUIAutomationInvokePattern>()).and_then(|p| unsafe { p.Invoke() });
        }
    }
    pause(1800);
    photo("125-tout-efface");
    close_panel();
    // Pareil sur une notification, chassée d'un clic.
    let _ = ToastNotificationManager::History().and_then(|h| h.ClearWithId(&HSTRING::from(NAME)));
    let (x, y) = (spot.left + 200, spot.top + 90);
    show_toast("Emma", "Tu viens ?", "");
    let dark = bright(around(&photo("122-notification"), x, y));
    mouse_to(x - 30, y);
    pause(300);
    mouse_to(x, y);
    pause(700);
    let lit = bright(around(&photo("123-notification-sous-la-souris"), x, y));
    click(spot.right - 43, spot.top + 33, false);
    let t = until(4, || windows().is_empty());
    away();
    show_toast("Emma", "Tu viens ?", "");
    let after = bright(around(&photo("124-la-suivante"), x, y));
    check(t.is_some() && lit > dark + 15.0 && (after - dark).abs() < 7.0, &format!("sur une notification aussi, chassée en {t:?} : {dark:.0}, {lit:.0}, puis {after:.0}"));
    until(12, || windows().is_empty());

    // L'interrupteur, puis GlassDesk fermé : ceux de Windows reviennent.
    let same = |name: &str, what: &str| {
        open_panel();
        let i = photo(name);
        let c = mean(&i, RECT { bottom: list.top + 60, ..list });
        let b = mean(&theirs_panel, RECT { bottom: list.top + 60, ..list });
        close_panel();
        let rims = |i: &image::RgbImage| (list_rim(i, list), card_rim(i, list));
        let ((x, y), (u, v)) = (rims(&theirs_panel), rims(&i));
        check(apart(c, b) < 5.0 && (x - u).abs() < 8.0 && (y - v).abs() < 8.0, &format!("{what} : celui de Windows revient, {b:.0?} et {c:.0?}, liserés {x:.0} et {u:.0}, {y:.0} et {v:.0}"));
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

    // GlassDesk s'ouvre pendant qu'il dort : personne ne peut y entrer, il faut attendre son réveil.
    let t = until(50, asleep);
    info(&format!("endormi en {t:?}"));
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
    (corner_rim(&i), card(&i))
}
/// Celui du calendrier, dans le coin de l'écran.
fn corner_rim(i: &image::RgbImage) -> f32 {
    let (w, h) = (i.width() as i32, i.height() as i32);
    card_rim(i, RECT { left: w - 360, top: 0, right: w, bottom: h - 48 })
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
    let b = corner_rim(&photo("142-arrete-net-panneau-ouvert"));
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

    // Encore et encore : Windows redonne souvent au suivant le numéro par lequel le précédent était surveillé.
    let mut all_good = vec![];
    for i in 0..4 {
        let mut p = other()?;
        pause(5500);
        let a = look(&format!("{}-relance", 160 + i), true).0;
        let _ = p.kill();
        let _ = p.wait();
        pause(700);
        let b = look(&format!("{}-arrete-net", 170 + i), true).0;
        all_good.push((ours(a) && !ours(b), a.round(), b.round()));
    }
    check(all_good.iter().all(|g| g.0), &format!("relancé et arrêté net quatre fois de plus : {:?}", all_good.iter().map(|g| (g.1, g.2)).collect::<Vec<_>>()));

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
    let c = corner_rim(&photo("146-place-cedee"));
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

/// Provisoire : quel programme dessine le panneau du son et du Wi-Fi, et de quoi il est fait.
fn quick() -> Result<()> {
    println!("rapide | Windows {} {}", command("ver"), command("reg query \"HKLM\\SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion\" /v UBR").replace("\r\n", " "));
    ready();
    for dll in ["Windows.UI.Xaml.dll", "Microsoft.UI.Xaml.dll", "Microsoft.UI.Xaml.Controls.dll"] {
        println!("rapide | chargent {dll} : {}", command(&format!("tasklist /m {dll} /fo csv /nh")).lines().map(|l| l.split(',').take(2).collect::<Vec<_>>().join(" ")).collect::<Vec<_>>().join(" | "));
    }
    let all = || {
        let mut v = visible();
        let mut last = None;
        for _ in 0..300 {
            let Some(h) = unsafe { FindWindowExW(None, last, None, None) }.ok().filter(|h| !h.is_invalid()) else { break };
            if unsafe { IsWindowVisible(h) }.as_bool() && !v.contains(&h) {
                v.push(h);
            }
            last = Some(h);
        }
        v
    };
    let cloaked = |h: HWND| {
        let mut c = 0u32;
        let _ = unsafe { windows::Win32::Graphics::Dwm::DwmGetWindowAttribute(h, windows::Win32::Graphics::Dwm::DWMWA_CLOAKED, &mut c as *mut _ as *mut _, 4) };
        c
    };
    let before: Vec<(HWND, u32)> = all().into_iter().map(|h| (h, cloaked(h))).collect();
    std::thread::spawn(|| unsafe {
        let _hooks = [(1u32, 0x7fffu32), (0x8000, 0x8003), (0x8017, 0x8018)].map(|(a, b)| SetWinEventHook(a, b, None, Some(any), 0, 0, WINEVENT_OUTOFCONTEXT));
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = DispatchMessageW(&m);
        }
    });
    pause(300);
    HEARD.lock().clear();
    let from = Instant::now();
    keys("win+a");
    pause(2500);
    photo("200-rapide-de-windows");
    for (t, e, w) in HEARD.lock().iter().filter(|(t, ..)| *t >= from).take(60) {
        println!("rapide | +{:.0?} {e:#06x} {w}", t.duration_since(from));
    }
    println!("rapide | devant : {}", describe(front()));
    let mut found = None;
    for h in all() {
        let c = cloaked(h);
        if c == 0 && !before.contains(&(h, 0)) {
            println!("rapide | apparue : {} en {:?}", describe(h), place(h));
            for (name, id, r, _) in buttons(h) {
                println!("rapide |   « {name} » #{id} {},{} {}x{}", r.left, r.top, r.right - r.left, r.bottom - r.top);
            }
            let mut pid = 0;
            unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
            if describe(h).to_lowercase().starts_with("shell") {
                found = Some(pid);
            }
        }
    }
    let Some(pid) = found else {
        println!("rapide | aucun programme trouvé");
        return Ok(());
    };
    let l = crate::win::barre::library()?;
    let _ = panneaux::share(&l);
    let t = Instant::now();
    let r = crate::win::barre::attach(pid, &l, "1,0");
    println!("rapide | y entrer : {r:?} en {:?}, dedans {:?}", t.elapsed(), until(4, dressed));
    pause(1200);
    photo("201-rapide-en-verre");
    dump("arbre");
    keys("esc");
    pause(1500);
    keys("win+a");
    pause(2000);
    photo("202-rapide-rouvert");
    // Une page intérieure : les sorties audio, le Wi-Fi…
    for (n, key) in ["sound output", "Manage Wi-Fi", "Accessibility", "Cast", "Project"].iter().enumerate() {
        let b = all().into_iter().filter(|h| describe(*h).to_lowercase().starts_with("shell") && cloaked(*h) == 0).flat_map(buttons).find(|b| b.0.contains(key));
        let Some((name, id, _, e)) = b else { continue };
        let p = unsafe { e.GetCurrentPattern(UIA_InvokePatternId) }.and_then(|p| p.cast::<IUIAutomationInvokePattern>()).and_then(|p| unsafe { p.Invoke() });
        println!("rapide | page « {name} » #{id} : {p:?}");
        pause(1800);
        photo(&format!("20{}-page", 3 + n));
        dump(&format!("page{n}"));
        keys("esc");
        pause(1200);
        if !all().into_iter().any(|h| describe(h).to_lowercase().starts_with("shellhost") && cloaked(h) == 0) {
            keys("win+a");
            pause(1800);
        }
    }
    keys("esc");
    Ok(())
}
unsafe extern "system" fn any(_: HWINEVENTHOOK, event: u32, h: HWND, object: i32, _: i32, _: u32, _: u32) {
    if object == OBJID_WINDOW.0 {
        let d = describe(h);
        if d.to_lowercase().starts_with("shell") {
            HEARD.lock().push((Instant::now(), event, d));
        }
    }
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
    let r = r.map(|r| card_rim(&i, r));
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
        info(&format!("un clic sur l'heure du deuxième écran : {t:?}, {r:?}, liseré {:.0?}", r.map(|r| card_rim(&i, r))));
        close_panel();
    }
    let _ = ToastNotificationManager::History().and_then(|h| h.ClearWithId(&HSTRING::from(NAME)));
}

/// De quoi ces panneaux sont faits, si la bibliothèque est la bavarde : construite avec `--features essai`, elle le note.
fn dump(what: &str) {
    let _ = std::fs::write(TREE, "");
    let mut last = None;
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, w!("GlassDeskPanneaux1"), None) } {
        if h.is_invalid() {
            break;
        }
        let _ = unsafe { SendMessageTimeoutW(h, WM_APP + 30, WPARAM(0), LPARAM(0), SMTO_ABORTIFHUNG, 3000, None) };
        last = Some(h);
    }
    for l in std::fs::read_to_string(TREE).unwrap_or_default().lines() {
        println!("{what} | {l}");
    }
}

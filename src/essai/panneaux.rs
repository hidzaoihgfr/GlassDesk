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
/// Une notification, et ce que l'écran montre à sa place une fois qu'elle est là.
fn show_toast(title: &str, text: &str, more: &str) -> Option<Duration> {
    if let Err(e) = toast(title, text, more) {
        info(&format!("envoi : {e:#}"));
    }
    let t = until(6, || !windows().is_empty());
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
fn dressed() -> bool {
    unsafe { FindWindowExW(Some(HWND_MESSAGE), None, w!("GlassDeskPanneaux1"), None) }.is_ok_and(|h| !h.is_invalid())
}

fn glass() -> Result<()> {
    command(&format!("reg add HKCU\\Software\\Classes\\AppUserModelId\\{NAME} /v DisplayName /d Messages /f"));
    kill(&["wsl.exe"]);
    tidy();
    ready_files();
    // Ceux de Windows, pour comparer.
    let ok = loud();
    check(ok, "« Ne pas déranger » est éteint");
    let bare = photo("110-bureau");
    open_panel();
    let list = windows().into_iter().map(place).next().unwrap_or_default();
    let theirs_panel = photo("111-panneau-de-windows");
    close_panel();
    let t = show_toast("Emma", "On se retrouve à 20 h devant le cinéma ?", "");
    let theirs_toast = photo("112-notification-de-windows");
    let spot = windows().into_iter().map(place).next().unwrap_or_default();
    info(&format!("panneau {list:?}, notification {spot:?} en {t:?}"));
    until(12, || windows().is_empty());

    let shared = settings(Look::Island, true);
    shared.config.lock().toasts = true;
    let desk = Desk::start(shared.clone());
    let t = until(20, dressed);
    let host = panneaux::host();
    check(t.is_some(), &format!("GlassDesk y est entré en {t:?}, programme {host:?}"));
    open_panel();
    let i = photo("113-panneau-en-verre");
    let (a, b, c) = (mean(&bare, list), mean(&theirs_panel, list), mean(&i, list));
    check(apart(c, b) > 6.0, &format!("le panneau est en verre : bureau {a:.0?}, celui de Windows {b:.0?}, le nôtre {c:.0?}"));
    close_panel();
    for (n, (title, text, more)) in [("Emma", "On se retrouve à 20 h devant le cinéma ?", ""), ("Lucas", "Regarde ce que j'ai trouvé pour ce soir !", "<actions><action content='Répondre' arguments='a'/><action content='Plus tard' arguments='b'/></actions>"), ("Banque", "Votre code est 123 456. Ne le donnez à personne, même à quelqu'un qui dit appeler de la banque.", "")].into_iter().enumerate() {
        let t = show_toast(title, text, more);
        let i = photo(&format!("114-notification-{n}"));
        if n == 0 {
            let (a, b, c) = (mean(&bare, spot), mean(&theirs_toast, spot), mean(&i, spot));
            check(t.is_some() && apart(c, b) > 6.0, &format!("une notification est en verre, en {t:?} : bureau {a:.0?}, celle de Windows {b:.0?}, la nôtre {c:.0?}"));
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
    close_panel();

    // L'interrupteur, puis GlassDesk fermé : ceux de Windows reviennent.
    let same = |name: &str, what: &str| {
        open_panel();
        let i = photo(name);
        let c = mean(&i, RECT { bottom: list.top + 60, ..list });
        let b = mean(&theirs_panel, RECT { bottom: list.top + 60, ..list });
        close_panel();
        check(apart(c, b) < 5.0, &format!("{what} : celui de Windows revient, {b:.0?} et {c:.0?}"));
    };
    shared.config.lock().toasts = false;
    desk.dress();
    pause(1500);
    same("117-interrupteur-eteint", "interrupteur éteint");
    shared.config.lock().toasts = true;
    desk.dress();
    pause(1500);
    open_panel();
    let c = mean(&photo("118-rallume"), list);
    check(apart(c, mean(&theirs_panel, list)) > 6.0, &format!("rallumé, le verre revient : {c:.0?}"));
    close_panel();
    desk.close();
    pause(1200);
    same("119-glassdesk-ferme", "GlassDesk fermé");
    check(panneaux::host() == host, &format!("le programme de Windows n'est jamais tombé : {host:?}, puis {:?}", panneaux::host()));
    Ok(())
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

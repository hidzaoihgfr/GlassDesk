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
    probe()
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
    for f in [TREE, EVENTS] {
        let _ = std::fs::write(f, "");
        println!("sonde | {}", command(&format!("icacls {f} /grant *S-1-15-2-1:(M) *S-1-15-2-2:(M) *S-1-1-0:(M)")).replace("\r\n", " "));
    }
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

//! Le panneau du son et du Wi-Fi, sur un vrai Windows.
use super::menu::*;
use super::musique::{busy, Fake};
use super::panneaux::{ask, asleep, bright, buttons, command, dump, mean, ready, rim, shines, watch_closely};
use super::*;
use crate::win::panneaux::{self, host, QUICK};
use windows::core::Interface;
use windows::Win32::System::Com::*;
use windows::Win32::UI::Accessibility::*;

/// Sa fenêtre, si elle se voit.
fn panel() -> Option<HWND> {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
    let h = unsafe { FindWindowW(w!("ControlCenterWindow"), None) }.ok().filter(|h| !h.is_invalid())?;
    let mut hidden = 0u32;
    let _ = unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut hidden as *mut _ as *mut _, 4) };
    (hidden == 0 && unsafe { IsWindowVisible(h) }.as_bool()).then_some(h)
}
fn open() -> Option<Duration> {
    if panel().is_some() {
        close();
    }
    keys("win+a");
    let t = until(8, || panel().is_some());
    pause(1700);
    t
}
fn close() {
    for _ in 0..3 {
        if panel().is_none() {
            break;
        }
        // Depuis une page intérieure, le premier ne fait que revenir en arrière.
        keys("esc");
        until(1, || panel().is_none());
    }
    pause(400);
}
fn inside() -> bool {
    super::panneaux::inside(QUICK.file)
}
/// Un morceau du panneau : sa place, et de quoi le presser.
fn piece(id: &str) -> Option<(RECT, IUIAutomationElement)> {
    buttons(panel()?).into_iter().find(|b| b.1 == id && b.2.right > b.2.left).map(|b| (b.2, b.3))
}
fn invoke(e: &IUIAutomationElement) -> bool {
    unsafe { e.GetCurrentPattern(UIA_InvokePatternId) }.and_then(|p| p.cast::<IUIAutomationInvokePattern>()).and_then(|p| unsafe { p.Invoke() }).is_ok()
}
/// La couleur du plus clair des grands boutons : celui qui est allumé, s'il y en a un.
fn lit(i: &image::RgbImage) -> Option<[f32; 3]> {
    let all = buttons(panel()?);
    let big = all.iter().filter(|b| b.1.starts_with("Microsoft.QuickAction.") && b.2.right - b.2.left > 60);
    big.map(|b| hue(i, b.2)).max_by(|a, b| a.iter().sum::<f32>().total_cmp(&b.iter().sum()))
}
/// Sa couleur, à gauche de l'icône.
fn hue(i: &image::RgbImage, r: RECT) -> [f32; 3] {
    mean(i, RECT { left: r.left + 8, top: r.top + 12, right: r.left + 28, bottom: r.bottom - 12 })
}
fn is_white(c: [f32; 3]) -> bool {
    let (low, high) = (c[0].min(c[1]).min(c[2]), c[0].max(c[1]).max(c[2]));
    low > 185.0 && high - low < 26.0
}
/// Le panneau ouvert : son liseré, la couleur d'un bouton allumé, et sa couleur à lui.
fn look(name: &str) -> (f32, Option<[f32; 3]>, [f32; 3]) {
    open();
    let i = photo(name);
    let r = piece("ControlCenterRegion").map(|p| p.0).unwrap_or_default();
    let bottom = RECT { left: r.left + 20, top: r.bottom - 40, right: r.left + 200, bottom: r.bottom - 10 };
    (rim(&i, r.left, r.top), lit(&i).filter(|c| is_white(*c) || c[2] > c[0] + 60.0), mean(&i, bottom))
}

pub fn run(part: &str) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    match part {
        "secours" => rescue(),
        "cent" => hundred(true),
        "cent-sans" => hundred(false),
        _ => glass(),
    }
}

fn glass() -> Result<()> {
    ready();
    // La première fois, il découvre encore l'écran : le bouton « Caster » ne s'allume qu'ensuite.
    look("200-celui-de-windows");
    let (theirs, blue, dark) = look("200-celui-de-windows");
    info(&format!("celui de Windows : liseré {theirs:.0}, bouton allumé {blue:.0?}, fond {dark:.0?}"));
    dump("vide");
    close();
    // Les touches du volume montrent aussi un petit panneau.
    let loud = || {
        for up in [false, true] {
            key(windows::Win32::UI::Input::KeyboardAndMouse::VK_VOLUME_UP, up);
        }
        pause(700);
    };
    loud();
    photo("201-touche-du-son-de-windows");
    pause(3500);

    // Comme à l'ouverture de la session : ce programme n'a encore rien montré.
    kill(&["ShellHost.exe"]);
    let t = until(20, || host(QUICK.file).is_some());
    info(&format!("ShellHost relancé en {t:?}"));
    pause(2500);
    let shared = settings(Look::Island, true);
    shared.config.lock().toasts = true;
    shared.config.lock().quick = true;
    let desk = Desk::start(shared.clone());
    pause(5000);
    let first = host(QUICK.file);
    info(&format!("avant la première ouverture : habillé {}, programme {first:?}", inside()));
    watch_closely("202-premiere-ouverture", || keys("win+a"), || panel().is_some(), inside);
    check(inside(), "habillé dès la première ouverture");
    close();
    let (ours, white, glass) = look("203-en-verre");
    check(shines(ours, theirs), &format!("le panneau est en verre : liseré {theirs:.0} puis {ours:.0}, fond {dark:.0?} puis {glass:.0?}"));
    check(blue.is_none() || white.is_some_and(is_white), &format!("un bouton allumé est blanc : {blue:.0?} puis {white:.0?}"));
    dump("rapide");
    if ask("réveil", 1) {
        pause(900);
        photo("217-curseur-et-interrupteur");
        dump("moities");
        ask("rangé", 1);
    }
    // La lumière suit la souris.
    if let Some((r, _)) = piece("ControlCenterRegion") {
        let (x, y) = (r.left + 170, r.bottom - 24);
        let around = |i: &image::RgbImage| mean(i, RECT { left: x - 30, top: y - 10, right: x + 30, bottom: y + 10 }).iter().sum::<f32>() / 3.0;
        let before = around(&photo("204-sans-la-souris"));
        mouse_to(x - 30, y);
        pause(250);
        mouse_to(x, y);
        pause(800);
        let lit = around(&photo("205-sous-la-souris"));
        close();
        mouse_to(300, 420);
        open();
        let after = around(&photo("206-souris-partie"));
        check(lit > before + 12.0 && (after - before).abs() < 7.0, &format!("la lumière suit la souris, puis s'éteint : {before:.0}, {lit:.0}, puis {after:.0}"));
    }
    // Ses pages intérieures.
    if let Some((_, e)) = piece("Microsoft.QuickAction.Cast") {
        let ok = invoke(&e);
        pause(1800);
        photo("207-page-caster");
        let back = piece("BackButton");
        check(ok && back.is_some(), "une page intérieure s'ouvre");
        dump("page");
    }
    close();
    // Celle du son, si la machine en a : le casque ou les haut-parleurs, et le volume de chaque application.
    open();
    if piece("VolumeL2Button").is_some_and(|(_, e)| invoke(&e)) {
        pause(1800);
        photo("211-page-du-son");
        dump("son");
    }
    close();
    // Celles du Wi-Fi et du Bluetooth : ces machines n'en ont pas, mais leurs pages s'ouvrent peut-être quand même.
    for (n, uri) in ["ms-availablenetworks:", "ms-actioncenter:controlcenter/bluetooth&showFooter=true", "ms-actioncenter:controlcenter/wifi&showFooter=true"].iter().enumerate() {
        command(&format!("start \"\" \"{uri}\""));
        let t = until(4, || panel().is_some());
        pause(1800);
        photo(&format!("{}-page-directe", 208 + n));
        let all: Vec<String> = panel().map(buttons).unwrap_or_default().into_iter().filter(|b| b.1.contains("Toggle") || b.1.contains("Title") || b.1.contains("Header")).map(|b| format!("« {} » #{} {},{} {}x{}", b.0, b.1, b.2.left, b.2.top, b.2.right - b.2.left, b.2.bottom - b.2.top)).collect();
        info(&format!("{uri} : {t:?}, {}", all.join(" | ")));
        dump(&format!("direct{n}"));
        close();
    }
    // Avec de la musique, une carte s'ajoute au-dessus.
    let fake = Fake::new()?;
    fake.play("Nuit blanche", "Les Témoins", [200, 60, 40])?;
    pause(1500);
    open();
    let i = photo("212-avec-la-musique");
    let card = piece("MediaTransportControlsRegion").or_else(|| piece("MediaTransportControls")).map(|p| p.0);
    check(card.is_some_and(|r| shines(rim(&i, r.left, r.top), 0.0)), &format!("la carte de la musique est en verre : {card:?}, liseré {:.0?}", card.map(|r| rim(&i, r.left, r.top))));
    dump("musique");
    close();
    fake.quit();
    loud();
    photo("213-touche-du-son");
    dump("volume");
    pause(3500);

    // L'interrupteur, puis GlassDesk fermé : celui de Windows revient.
    let back = |name: &str, what: &str| {
        let (r, b, d) = look(name);
        close();
        let same = blue.zip(b).is_none_or(|(x, y)| apart(x, y) < 6.0);
        check((r - theirs).abs() < 8.0 && same && apart(d, dark) < 6.0, &format!("{what} : celui de Windows revient, liseré {r:.0}, bouton {b:.0?}, fond {d:.0?}"));
    };
    shared.config.lock().quick = false;
    desk.dress();
    pause(1200);
    back("214-interrupteur-eteint", "interrupteur éteint");
    shared.config.lock().quick = true;
    desk.dress();
    pause(1200);
    let (r, w, _) = look("215-rallume");
    close();
    check(shines(r, theirs) && (blue.is_none() || w.is_some_and(is_white)), &format!("rallumé, le verre revient : liseré {r:.0}, bouton {w:.0?}"));
    desk.close();
    pause(1200);
    back("216-glassdesk-ferme", "GlassDesk fermé");
    check(first.is_some() && host(QUICK.file) == first, &format!("ce programme n'est jamais tombé : {first:?}, puis {:?}", host(QUICK.file)));
    Ok(())
}

/// Avec deux écrans, il est en verre là où Windows le montre.
pub fn two() {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    // Les photos commencent au coin du premier des écrans.
    let (x, y) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
    let t = open();
    let i = photo("155-deux-ecrans-son-et-wifi");
    let r = piece("ControlCenterRegion").map(|p| rim(&i, p.0.left - x, p.0.top - y));
    check(inside() && r.is_some_and(|r| shines(r, 0.0)), &format!("deux écrans : le son et le Wi-Fi en verre, en {t:?}, liseré {r:.0?}"));
    close();
}

/// Ce que fait chaque fil de ce programme, sans le déranger longtemps.
fn stacks(name: &str, pid: u32) {
    let kit = Path::new(r"C:\Program Files (x86)\Windows Kits\10\Debuggers");
    let cdb = kit.join(if cfg!(target_arch = "aarch64") { "arm64" } else { "x64" }).join("cdb.exe");
    let mut c = std::process::Command::new(cdb);
    c.args(["-pv", "-p", &pid.to_string(), "-y", "srv*C:\\symboles*https://msdl.microsoft.com/download/symbols", "-c", "~*k 40; q"]);
    match c.output() {
        Ok(o) => String::from_utf8_lossy(&o.stdout).lines().for_each(|l| println!("pile | {name} {pid} | {l}")),
        Err(e) => println!("pile | {name} : {e}"),
    }
}
/// Ouvert et fermé bien des fois, par les adresses de Windows comme par le clavier. Une commande qui ne revient pas : on cherche qui bloque.
fn hundred(with: bool) -> Result<()> {
    use std::os::windows::process::CommandExt;
    ready();
    let shared = settings(Look::Island, true);
    let desk = with.then(|| Desk::start(shared.clone()));
    pause(5000);
    // Le panneau de l'heure, une fois : son programme est habillé, puis se rendort.
    keys("win+n");
    pause(2500);
    keys("esc");
    let (begun, mut slow, mut missed, mut n, mut slept) = (Instant::now(), 0.0f32, 0, 0, 0);
    'all: while begun.elapsed() < Duration::from_secs(600) {
        // Il s'endort, puis trois adresses de suite, au rythme de l'essai qui a bloqué.
        if until(25, asleep).is_some() {
            slept += 1;
        }
        for uri in ["ms-availablenetworks:", "ms-actioncenter:controlcenter/bluetooth&showFooter=true", "ms-actioncenter:controlcenter/wifi&showFooter=true"] {
            n += 1;
            let from = Instant::now();
            let mut p = std::process::Command::new("cmd").raw_arg(format!("/c start \"\" \"{uri}\"")).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped()).spawn()?;
            let back = until(15, || p.try_wait().is_ok_and(|s| s.is_some()));
            slow = slow.max(from.elapsed().as_secs_f32());
            if back.is_none() {
                check(false, &format!("{uri} : bloqué à la {n}e fois, après {:.0?}, panneau visible {}, habillé {}", begun.elapsed(), panel().is_some(), inside()));
                photo("250-bloque");
                for name in ["cmd.exe", "ShellExperienceHost.exe", "ShellHost.exe", "sihost.exe", "explorer.exe"] {
                    if let Some(pid) = if name == "cmd.exe" { Some(p.id()) } else { host(name) } {
                        stacks(name, pid);
                    }
                }
                let _ = p.kill();
                break 'all;
            }
            if until(4, || panel().is_some()).is_none() {
                missed += 1;
            }
            pause(1800);
            photo("251-page");
            let _ = panel().map(buttons);
            close();
        }
    }
    info(&format!("endormi {slept} fois"));
    check(n > 30, &format!("GlassDesk {with} : ouvert {n} fois en {:.0?}, {missed} fois sans se montrer, la commande la plus lente en {slow:.1} s", begun.elapsed()));
    if let Some(d) = desk {
        d.close();
    }
    Ok(())
}

/// La version d'après prend la place ici aussi, même quand plusieurs GlassDesk ont frappé avant la première ouverture : Windows a gardé
/// chaque demande.
pub fn next(library: &Path) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    ready();
    // Un programme tout neuf, sans demande en attente.
    let renew = || {
        let first = host(QUICK.file);
        kill(&["ShellHost.exe"]);
        until(20, || host(QUICK.file).is_some_and(|p| Some(p) != first));
        pause(1500);
    };
    renew();
    let (theirs, _, _) = look("32-son-et-wifi-de-windows");
    close();
    renew();
    for _ in 0..2 {
        let desk = Desk::start(settings(Look::Island, true));
        pause(2500);
        desk.close();
        pause(500);
    }
    let pid = host(QUICK.file).context("ShellHost")?;
    let (a, _, _) = look("33-deux-demandes");
    close();
    let came = inside();
    panneaux::give_way(pid);
    let t = until(5, || !inside());
    pause(900);
    let (b, _, _) = look("34-partie");
    close();
    check(came && shines(a, theirs) && t.is_some() && !shines(b, theirs), &format!("son et Wi-Fi : entrée ({a:.0}), la bibliothèque part en {t:?}, celui de Windows revient ({b:.0}, avant {theirs:.0})"));
    panneaux::share(library)?;
    let ok = barre::attach(pid, library, "2,0")?;
    let t = until(5, || panneaux::is_next_loaded(pid));
    pause(500);
    let (c, _, _) = look("35-la-suivante");
    close();
    check(ok && shines(c, theirs) && host(QUICK.file) == Some(pid), &format!("la version d'après y prend la place en {t:?}, liseré {c:.0}"));
    Ok(())
}

fn rescue() -> Result<()> {
    ready();
    let (theirs, _, plain) = look("220-celui-de-windows");
    close();
    let first = host(QUICK.file);
    let mut all = vec![];
    for n in 0..4 {
        let mut p = std::process::Command::new(std::env::current_exe()?).arg("--essai-menu-seul").stdout(std::process::Stdio::null()).spawn()?;
        pause(5500);
        let a = look(&format!("{}-un-autre", 221 + n)).0;
        // Arrêté net, une fois panneau ouvert, une fois fermé.
        if n % 2 == 1 {
            close();
        }
        let _ = p.kill();
        let _ = p.wait();
        pause(900);
        let b = if n % 2 == 1 { look(&format!("{}-arrete-net", 231 + n)).0 } else { panel().map(|_| rim(&photo(&format!("{}-arrete-net", 231 + n)), piece("ControlCenterRegion").map_or(0, |p| p.0.left), piece("ControlCenterRegion").map_or(0, |p| p.0.top))).unwrap_or_default() };
        close();
        all.push((shines(a, theirs) && !shines(b, theirs), a.round(), b.round()));
    }
    check(all.iter().all(|g| g.0), &format!("quatre GlassDesk arrêtés net, celui de Windows revient (liseré {theirs:.0}) : {:?}", all.iter().map(|g| (g.1, g.2)).collect::<Vec<_>>()));

    let shared = settings(Look::Island, true);
    shared.config.lock().quick = true;
    let desk = Desk::start(shared.clone());
    pause(3500);
    // Ouvert et fermé bien des fois.
    let weight = || command("powershell -NoProfile -Command \"[int]((Get-Process ShellHost).PrivateMemorySize64 / 1MB)\"").trim().parse::<i64>().unwrap_or_default();
    let turns = |n: usize| {
        (0..n)
            .filter(|_| {
                keys("win+a");
                let ok = until(5, || panel().is_some()).is_some();
                pause(350);
                close();
                ok
            })
            .count()
    };
    turns(4);
    let m = weight();
    let n = turns(20);
    let after = weight();
    check(n >= 19 && m > 0 && after < m + 15, &format!("ouvert {n} fois sur 20 : {m} Mo, puis {after}"));
    // Le programme de Windows tombe ou redémarre : il est rhabillé à sa prochaine ouverture.
    check(host(QUICK.file) == first, &format!("jusque-là, il n'est jamais tombé : {first:?}, puis {:?}", host(QUICK.file)));
    kill(&["ShellHost.exe"]);
    let t = until(20, || host(QUICK.file).is_some_and(|p| Some(p) != first));
    pause(1500);
    watch_closely("240-relance", || keys("win+a"), || panel().is_some(), inside);
    check(t.is_some() && inside(), &format!("relancé par Windows en {t:?}, il est rhabillé"));
    close();

    // Windows en clair : le verre reste sombre.
    bright(true);
    let light = |c: [f32; 3]| c.iter().sum::<f32>() / 3.0;
    let (r, w, c) = look("241-windows-en-clair");
    close();
    shared.config.lock().quick = false;
    desk.dress();
    pause(1200);
    let (_, _, d) = look("242-celui-de-windows-en-clair");
    close();
    check(shines(r, 0.0) && light(c) < 130.0 && light(d) > 170.0, &format!("Windows en clair, le verre reste sombre : {c:.0?}, bouton {w:.0?}, celui de Windows {d:.0?}"));
    bright(false);
    let (r, _, d) = look("243-de-nouveau-en-sombre");
    close();
    check((r - theirs).abs() < 8.0 && apart(d, plain) < 6.0, &format!("de nouveau en sombre, celui de Windows est intact : liseré {theirs:.0} et {r:.0}, fond {plain:.0?} et {d:.0?}"));
    desk.close();

    // L'interrupteur éteint avant la première ouverture : la demande était déjà partie, mais c'est celui de Windows qui se montre.
    let renew = || {
        let first = host(QUICK.file);
        kill(&["ShellHost.exe"]);
        until(20, || host(QUICK.file).is_some_and(|p| Some(p) != first));
        pause(1500);
    };
    // En cinq secondes, combien ce programme et GlassDesk ont-ils calculé, en pourcentage d'un cœur ?
    let idle = |when: &str| {
        let pids = [host(QUICK.file).unwrap_or(0), std::process::id()];
        let (a, t) = (pids.map(busy), Instant::now());
        pause(5000);
        let (b, t) = (pids.map(busy), t.elapsed().as_secs_f32());
        let of = [0, 1].map(|i| (b[i] - a[i]) / t * 100.0);
        check(of[0] < 3.0 && of[1] < 6.0, &format!("{when}, tout se repose : son programme {:.1} %, GlassDesk {:.1} % d'un cœur", of[0], of[1]));
    };
    renew();
    shared.config.lock().quick = true;
    let desk = Desk::start(shared.clone());
    pause(3500);
    idle("la demande en attente");
    shared.config.lock().quick = false;
    desk.dress();
    pause(500);
    let (r, _, d) = look("245-eteint-avant");
    check(inside() && (r - theirs).abs() < 8.0 && apart(d, plain) < 6.0, &format!("éteint avant la première ouverture, celui de Windows se montre : liseré {r:.0}, fond {d:.0?}"));
    close();
    shared.config.lock().quick = true;
    desk.dress();
    open();
    close();
    pause(2500);
    idle("le panneau refermé, la bibliothèque dedans");
    desk.close();

    // Un GlassDesk frappe pendant que ce programme n'est pas prêt, puis s'en va. Windows garde la demande pour la première ouverture.
    renew();
    let mut p = std::process::Command::new(std::env::current_exe()?).arg("--essai-menu-seul").stdout(std::process::Stdio::null()).spawn()?;
    pause(3000);
    let _ = p.kill();
    let _ = p.wait();
    pause(1500);
    let (r, _, d) = look("244-frappe-puis-parti");
    check((r - theirs).abs() < 8.0 && apart(d, plain) < 6.0, &format!("un GlassDesk frappe puis s'en va, habillé {} : celui de Windows reste, liseré {r:.0}, fond {d:.0?}", inside()));
    close();
    Ok(())
}

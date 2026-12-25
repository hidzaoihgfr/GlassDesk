//! Un menu Démarrer à nous est-il possible ? Chaque point est essayé sur un vrai Windows. Jamais livré à quelqu'un.
mod barre;
mod guetteur;
mod outils;

use anyhow::Result;
use outils::*;
use std::process::{Child, Command, Stdio};
use std::time::Instant;
use windows::core::{w, Interface, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Security::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Power::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Shutdown::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn tell(ok: bool, what: &str) {
    println!("{} {what}", if ok { "OUI    " } else { "NON    " });
}
fn info(what: &str) {
    println!("INFO    {what}");
}

/// Ce programme, lancé à part avec d'autres consignes.
fn me() -> Command {
    Command::new(std::env::current_exe().unwrap_or_default())
}
fn keys(list: &[&str]) {
    let _ = me().arg("frappe").args(list).status();
}

/// Le guetteur, et ce qu'il raconte.
struct Watcher {
    child: Child,
    log: std::path::PathBuf,
}
impl Watcher {
    fn start(name: &str, args: &[&str]) -> Watcher {
        let log = std::path::PathBuf::from(format!("C:\\Users\\Public\\guetteur-{name}.txt"));
        let f = std::fs::File::create(&log).expect("journal du guetteur");
        let child = me().arg("guetteur").args(args).stdout(Stdio::from(f)).spawn().expect("guetteur");
        let w = Watcher { child, log };
        until(9000, || w.has("PRÊT"));
        pause(400);
        w
    }
    fn text(&self) -> String {
        std::fs::read_to_string(&self.log).unwrap_or_default()
    }
    fn has(&self, what: &str) -> bool {
        self.text().contains(what)
    }
    fn count(&self, what: &str) -> usize {
        self.text().matches(what).count()
    }
    fn kill(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        pause(500);
    }
    fn dump(&self) {
        self.text().lines().for_each(|l| println!("        | {l}"));
    }
}
impl Drop for Watcher {
    fn drop(&mut self) {
        let _ = self.child.kill();
    }
}

/// Ferme ce qui traîne : le menu de Windows, puis le nôtre.
fn tidy() {
    for _ in 0..3 {
        if start_menu() == (false, false) && !ours().0 {
            break;
        }
        keys(&["esc"]);
        pause(500);
    }
}

fn windows_key() {
    println!("--- la touche Windows");
    info(&format!("devant au départ : {}", describe(front())));
    keys(&["win"]);
    let t = until(2500, || start_menu() != (false, false));
    pause(700);
    tell(t.is_some(), &format!("sans rien, la touche ouvre le menu de Windows : {:?} en {t:?} ms", start_menu()));
    photo("1-menu-de-windows");
    tidy();

    // Ce que font ces deux raccourcis sur cette machine, sans GlassDesk.
    for (name, k) in [("Windows + V", "win+v"), ("Windows + Maj + S", "win+maj+s")] {
        let before = shown();
        keys(&[k]);
        pause(3500);
        info(&format!("sans GlassDesk, {name} : {:?}", shown().into_iter().filter(|s| !before.contains(s)).collect::<Vec<_>>()));
        photo(&format!("0-{}", k.replace('+', "-")));
        keys(&["esc"]);
        let _ = Command::new("taskkill").args(["/F", "/IM", "PickerHost.exe", "/IM", "SnippingTool.exe"]).stdout(Stdio::null()).stderr(Stdio::null()).status();
        pause(900);
    }
    tidy();
    let mut g = Watcher::start("touche", &[]);
    let mut theirs = 0;
    let mut mine = 0;
    for i in 0..6 {
        keys(&["win"]);
        let t = until(1500, || ours().0);
        // Le menu de Windows aurait largement le temps de s'ouvrir.
        for _ in 0..12 {
            theirs += (start_menu() != (false, false)) as u32;
            pause(50);
        }
        mine += (t.is_some() && ours() == (true, true)) as u32;
        if i == 0 {
            photo("2-notre-menu");
            keys(&["ecrire:note"]);
            pause(200);
            tell(g.count("LETTRE") == 4, &format!("on tape directement : {} lettres reçues sur 4", g.count("LETTRE")));
            keys(&["esc"]);
            tell(until(800, || !ours().0).is_some(), "Échap le ferme");
        } else {
            keys(&["win"]);
            pause(350);
        }
    }
    tell(mine == 6 && theirs == 0, &format!("la touche ouvre le nôtre {mine} fois sur 6, devant ; celui de Windows aperçu {theirs} fois"));
    tell(g.has("FERMÉ par la touche") && !ours().0, &format!("la touche le referme : {} fois", g.count("FERMÉ par la touche")));
    // Aussitôt après la touche, sans attendre que le menu soit là.
    let before = g.count("LETTRE");
    for _ in 0..5 {
        keys(&["win", "ecrire:note"]);
        pause(300);
        keys(&["esc"]);
        pause(300);
    }
    tell(g.count("LETTRE") - before == 20, &format!("tapées aussitôt après la touche : {} lettres reçues sur 20", g.count("LETTRE") - before));
    keys(&["win"]);
    until(1000, || ours().0);
    let (w, _) = screen();
    keys(&[&format!("clic:{},120", w - 60)]);
    pause(400);
    tell(g.has("FERMÉ à côté") && !ours().0, "un clic à côté le ferme");

    println!("--- les raccourcis, pendant ce temps");
    let each = |name: &str, list: &[&str], what: &str| {
        let before = shown();
        keys(list);
        let t = until(6000, || shown().iter().any(|s| !before.contains(s) && s.to_lowercase().contains(what)));
        pause(500);
        let new: Vec<String> = shown().into_iter().filter(|s| !before.contains(s)).collect();
        tell(t.is_some() && !ours().0 && start_menu() == (false, false), &format!("{name} marche comme avant : {new:?}"));
        photo(&format!("3-{}", name.to_lowercase().replace(" + ", "-")));
        new
    };
    each("Windows + E", &["win+e"], "cabinetwclass");
    each("Windows + R", &["win+r"], "#32770");
    keys(&["esc"]);
    pause(300);
    each("Windows + V", &["win+v"], "");
    keys(&["esc"]);
    pause(400);
    each("Windows + I", &["win+i"], "settings");
    each("Windows + Maj + S", &["win+maj+s"], "snipping");
    keys(&["esc"]);
    let _ = Command::new("taskkill").args(["/F", "/IM", "PickerHost.exe", "/IM", "SnippingTool.exe"]).stdout(Stdio::null()).stderr(Stdio::null()).status();
    pause(700);
    keys(&["win+d"]);
    pause(900);
    tell(!ours().0, &format!("Windows + D : devant, {}", describe(front())));
    keys(&["ctrl+esc"]);
    pause(1200);
    info(&format!("Ctrl + Échap ouvre toujours celui de Windows : {:?}, le nôtre {:?}", start_menu(), ours()));
    tidy();
    g.dump();

    println!("--- si GlassDesk plante");
    g.kill();
    keys(&["win"]);
    let t = until(2500, || start_menu() != (false, false));
    tell(t.is_some(), &format!("arrêté brutalement : le menu de Windows revient tout seul, en {t:?} ms"));
    tidy();
    let g = Watcher::start("fige", &["--fige"]);
    pause(900);
    keys(&["win"]);
    let t = until(2500, || start_menu() != (false, false));
    tell(t.is_some(), &format!("figé : le menu de Windows s'ouvre quand même, en {t:?} ms"));
    drop(g);
    tidy();
}

fn game() {
    println!("--- pendant un jeu");
    let g = Watcher::start("jeu", &[]);
    let mut full = me().arg("plein").spawn().expect("faux jeu");
    let t = until(4000, || g.has("JEU true"));
    pause(500);
    let state = unsafe { SHQueryUserNotificationState() }.map(|s| s.0);
    info(&format!("jeu vu en {t:?} ms ; ce qu'en dit Windows : {state:?}"));
    keys(&["win"]);
    let u = until(2500, || start_menu() != (false, false));
    tell(t.is_some() && g.has("NE GUETTE PLUS true") && !ours().0, &format!("GlassDesk ne guette plus rien ; la touche ouvre celui de Windows : {u:?} ms"));
    tidy();
    let _ = full.kill();
    let t = until(4000, || g.count("GUETTE true") >= 2);
    pause(400);
    keys(&["win"]);
    tell(t.is_some() && until(1500, || ours().0).is_some(), "le jeu fermé, notre menu revient");
    tidy();
    g.dump();
}

/// Un GlassDesk ordinaire, et une fenêtre d'administrateur devant lui.
fn admin() -> Result<()> {
    println!("--- devant une fenêtre d'administrateur");
    let uac = unsafe {
        let (mut v, mut n) = (0u32, 4u32);
        let _ = RegGetValueW(HKEY_LOCAL_MACHINE, w!("SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Policies\\System"), w!("EnableLUA"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n));
        v
    };
    info(&format!("cet essai est au niveau {:#x} ; contrôle des comptes : {uac}", integrity()));
    let log = "C:\\sonde\\guetteur.txt";
    let _ = std::fs::create_dir_all("C:\\sonde");
    std::fs::copy(std::env::current_exe()?, "C:\\sonde\\sonde.exe")?;
    std::fs::write(log, "")?;
    let _ = Command::new("icacls").args(["C:\\sonde", "/grant", "*S-1-1-0:(OI)(CI)F", "/T"]).stdout(Stdio::null()).status();
    // Le même programme, ramené au niveau d'une application ordinaire : c'est ce niveau que Windows compare.
    let ordinary = |args: &str| -> Result<PROCESS_INFORMATION> {
        unsafe {
            let mut t = HANDLE::default();
            DuplicateTokenEx(my_token()?, TOKEN_ALL_ACCESS, None, SecurityImpersonation, TokenPrimary, &mut t)?;
            let mut sid = PSID::default();
            AllocateAndInitializeSid(&SID_IDENTIFIER_AUTHORITY { Value: [0, 0, 0, 0, 0, 16] }, 1, 0x2000, 0, 0, 0, 0, 0, 0, 0, &mut sid)?;
            let l = TOKEN_MANDATORY_LABEL { Label: SID_AND_ATTRIBUTES { Sid: sid, Attributes: 0x20 } };
            SetTokenInformation(t, TokenIntegrityLevel, &l as *const _ as *const _, std::mem::size_of_val(&l) as u32)?;
            let mut line = wide(&format!("C:\\sonde\\sonde.exe {args}"));
            let si = STARTUPINFOW { cb: std::mem::size_of::<STARTUPINFOW>() as u32, ..Default::default() };
            let mut pi = PROCESS_INFORMATION::default();
            CreateProcessAsUserW(Some(t), None, Some(PWSTR(line.as_mut_ptr())), None, None, false, CREATE_NO_WINDOW, None, None, &si, &mut pi)?;
            Ok(pi)
        }
    };
    unsafe {
        let pi = ordinary(&format!("guetteur --journal {log}"))?;
        let read = || std::fs::read_to_string(log).unwrap_or_default();
        let t = until(9000, || read().contains("PRÊT"));
        info(&format!("GlassDesk ordinaire lancé en {t:?} ms : {}", read().lines().find(|l| l.starts_with("NIVEAU")).unwrap_or("rien")));
        pause(400);
        // Une application ordinaire devant : le cas de tous les jours.
        let app = ordinary("fenetre")?;
        until(4000, || shown().iter().any(|s| s.contains("Administrateur")));
        pause(500);
        keys(&["clic:420,130"]);
        pause(500);
        info(&format!("devant : {}", describe(front())));
        let (mut mine, mut theirs) = (0, 0);
        for _ in 0..6 {
            keys(&["win", "ecrire:note"]);
            pause(400);
            mine += (ours() == (true, true)) as u32;
            theirs += (start_menu() != (false, false)) as u32;
            keys(&["win"]);
            pause(400);
        }
        tell(mine == 6 && theirs == 0, &format!("devant une application ordinaire : notre menu {mine} fois sur 6, celui de Windows {theirs} fois, {} lettres sur 24", read().matches("LETTRE").count()));
        info(&format!("refermé, on retrouve : {}", describe(front())));
        let before = shown();
        keys(&["win+e"]);
        let t = until(6000, || shown().iter().any(|s| !before.contains(s) && s.contains("CabinetWClass")));
        tell(t.is_some() && !ours().0, "et Windows + E marche toujours");
        let _ = TerminateProcess(app.hProcess, 0);
        pause(500);
        // Devant le bureau, puis devant une fenêtre de cet essai, qui a les droits d'administrateur.
        keys(&["win+d"]);
        pause(700);
        keys(&["win"]);
        let a = until(1500, || ours().0);
        tell(a.is_some(), &format!("devant le bureau, un GlassDesk ordinaire ouvre notre menu : {a:?} ms, {}", describe(front())));
        tidy();
        let mut up = me().arg("fenetre").spawn()?;
        until(3000, || describe(front()).contains("Administrateur"));
        pause(500);
        let was = read().matches("VUES").count();
        info(&format!("devant : {}", describe(front())));
        keys(&["win"]);
        pause(1500);
        let (o, s) = (ours(), start_menu());
        info(&format!("devant l'administrateur : le nôtre {o:?}, celui de Windows {s:?}, touche vue par GlassDesk : {}", read().matches("VUES").count() > was));
        tell(o.0, "notre menu s'ouvre aussi devant une fenêtre d'administrateur");
        photo("5-administrateur");
        tidy();
        let _ = up.kill();
        read().lines().for_each(|l| println!("        | {l}"));
        let _ = TerminateProcess(pi.hProcess, 0);
    }
    pause(500);
    Ok(())
}

fn start_button(library: &str) {
    println!("--- le bouton Démarrer");
    // Sur ces machines, Windows ouvre parfois son menu tout seul au démarrage.
    tidy();
    info(&format!("menu de Windows au départ : {:?}", start_menu()));
    let place = format!("{}\\GlassDesk\\barre.txt", std::env::var("LOCALAPPDATA").unwrap_or_default());
    let _ = std::fs::create_dir_all(place.trim_end_matches("\\barre.txt"));
    let _ = std::fs::remove_file(&place);
    let mut g = Watcher::start("bouton", &["--barre", library]);
    until(9000, || std::path::Path::new(&place).exists());
    pause(2500);
    let t = std::fs::read_to_string(&place).unwrap_or_default();
    // Le premier bouton du groupe des applications.
    let at = t.lines().find(|l| l.starts_with("+ ") && l.contains("ExperienceToggleButton")).and_then(|l| {
        let mut n = l[2..].split(' ').next()?.split('-').filter_map(|v| v.parse::<i32>().ok());
        Some((n.next()? + n.next()?) / 2)
    });
    let Some(x) = at else {
        tell(false, &format!("bouton introuvable : {t}"));
        return g.dump();
    };
    let y = screen().1 - 24;
    let click = |k: &str| keys(&[&format!("{k}:{x},{y}")]);
    click("clic");
    let t = until(2000, || ours().0);
    pause(900);
    tell(t.is_some() && start_menu() == (false, false), &format!("un clic à {x} ouvre le nôtre en {t:?} ms, celui de Windows : {:?}", start_menu()));
    photo("4-bouton");
    click("clic");
    pause(600);
    tell(!ours().0 && start_menu() == (false, false), &format!("un second clic le referme : le nôtre {:?}, celui de Windows {:?}", ours(), start_menu()));
    for i in 0..4 {
        click("clic");
        pause(500);
        tell(ours().0 == (i % 2 == 0) && start_menu() == (false, false), &format!("clic {} : le nôtre {:?}", i + 3, ours().0));
    }
    tidy();
    let before = shown();
    click("droit");
    pause(1800);
    let new: Vec<String> = shown().into_iter().filter(|s| !before.contains(s)).collect();
    tell(!new.is_empty() && !ours().0, &format!("le clic droit garde le menu de Windows : {new:?}"));
    photo("4-clic-droit");
    keys(&["esc"]);
    g.dump();
    g.kill();
    pause(2500);
    click("clic");
    let t = until(2500, || start_menu() != (false, false));
    tell(t.is_some(), &format!("GlassDesk arrêté brutalement : le bouton rouvre celui de Windows en {t:?} ms"));
    photo("4-bouton-rendu");
    tidy();
}

/// L'écran où l'on est : celui de la souris, avec un deuxième écran à côté.
fn two_screens(library: &str) {
    println!("--- deux écrans");
    let all = unsafe { [GetSystemMetrics(SM_CMONITORS), GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CXSCREEN)] };
    info(&format!("{} écrans, de {} à {} ; le premier fait {}", all[0], all[1], all[1] + all[2], all[3]));
    let g = Watcher::start("ecrans", &["--barre", library]);
    pause(3000);
    let place = || unsafe {
        let mut r = RECT::default();
        let _ = FindWindowW(w!("SondeMenu"), None).map(|h| GetWindowRect(h, &mut r));
        (r.left + r.right) / 2
    };
    // Le deuxième est à droite du premier.
    let other = |x: i32| x >= all[3];
    let mut rows = vec![];
    for (name, x) in [("premier", all[3] / 2), ("deuxième", all[3] + 300)] {
        unsafe {
            let _ = SetCursorPos(x, 300);
        }
        pause(300);
        keys(&["win"]);
        let t = until(1500, || ours().0);
        pause(500);
        let at = place();
        tell(t.is_some() && other(at) == (name == "deuxième") && start_menu() == (false, false), &format!("souris sur le {name} écran : notre menu est centré à {at}"));
        photo(&format!("8-{}", if name == "premier" { "premier" } else { "deuxieme" }));
        keys(&["esc"]);
        pause(500);
        rows.push(at);
    }
    g.dump();
}

fn icon(i: &IShellItem) -> Option<image::RgbImage> {
    unsafe {
        let b = i.cast::<IShellItemImageFactory>().ok()?.GetImage(SIZE { cx: 64, cy: 64 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK).ok()?;
        let dc = GetDC(None);
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: 64, biHeight: -64, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; 64 * 64 * 4];
        GetDIBits(dc, b, 0, 64, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        ReleaseDC(None, dc);
        let _ = DeleteObject(b.into());
        // Posée sur le gris du verre, pour la voir comme dans le menu.
        image::RgbImage::from_raw(64, 64, px.chunks(4).flat_map(|p| [p[2], p[1], p[0]].map(|v| (v as u32 + 38 * (255 - p[3] as u32) / 255).min(255) as u8)).collect())
    }
}

fn applications() -> Result<()> {
    println!("--- les applications");
    let t = Instant::now();
    let mut all: Vec<(String, String, IShellItem)> = vec![];
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut one = [None];
            if list.Next(&mut one, None).is_err() {
                break;
            }
            let Some(i) = one[0].take() else { break };
            let name = |k| i.GetDisplayName(k).map(|p| { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as *const _)); s }).unwrap_or_default();
            all.push((name(SIGDN_NORMALDISPLAY), name(SIGDN_PARENTRELATIVEPARSING), i.clone()));
        }
    }
    let listed = t.elapsed();
    let t = Instant::now();
    let icons: Vec<_> = all.iter().map(|a| icon(&a.2)).collect();
    let ok = icons.iter().flatten().count();
    tell(all.len() > 10 && ok * 10 > all.len() * 9, &format!("{} applications en {listed:.0?}, {ok} icônes en {:.0?}", all.len(), t.elapsed()));
    all.iter().take(14).for_each(|a| println!("        {} — {}", a.0, a.1));
    let mut sheet = image::RgbImage::from_pixel(12 * 80, 480, image::Rgb([38, 38, 38]));
    for (n, i) in icons.iter().flatten().take(72).enumerate() {
        image::imageops::replace(&mut sheet, i, (n as i64 % 12) * 80 + 8, (n as i64 / 12) * 80 + 8);
    }
    let _ = std::fs::create_dir_all("essai");
    sheet.save("essai/6-icones.jpg")?;
    // Ouvrir par son nom, comme le ferait le menu.
    if let Some(a) = all.iter().find(|a| a.1.to_lowercase().contains("notepad") || a.0.to_lowercase().contains("notepad")) {
        let before = shown();
        let what = HSTRING::from(format!("shell:AppsFolder\\{}", a.1));
        unsafe { ShellExecuteW(None, w!("open"), &what, None, None, SW_SHOWNORMAL) };
        let t = until(9000, || shown().iter().any(|s| !before.contains(s) && s.to_lowercase().contains("notepad")));
        tell(t.is_some(), &format!("{} s'ouvre par son nom en {t:?} ms", a.0));
    }
    Ok(())
}

/// Ce que Windows note déjà lui-même : la dernière fois que chaque programme a servi.
fn recent() {
    println!("--- les dernières utilisées");
    let mut all: Vec<(u64, u32, String)> = vec![];
    for id in ["{CEBFF5CD-ACE2-4F4F-9178-9926F41749EA}", "{F4E57C4B-2036-45F0-A9AB-443BCFE33D9F}"] {
        unsafe {
            let mut k = HKEY::default();
            let path = wide(&format!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\UserAssist\\{id}\\Count"));
            if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(path.as_ptr()), None, KEY_READ, &mut k).is_err() {
                continue;
            }
            for i in 0.. {
                let (mut name, mut n, mut data, mut size) = ([0u16; 1024], 1024u32, [0u8; 256], 256u32);
                if RegEnumValueW(k, i, Some(PWSTR(name.as_mut_ptr())), &mut n, None, None, Some(data.as_mut_ptr()), Some(&mut size)).is_err() {
                    break;
                }
                let plain: String = text(&name).chars().map(|c| match c {
                    'a'..='m' | 'A'..='M' => (c as u8 + 13) as char,
                    'n'..='z' | 'N'..='Z' => (c as u8 - 13) as char,
                    c => c,
                }).collect();
                if size >= 68 {
                    let when = u64::from_le_bytes(data[60..68].try_into().unwrap_or_default());
                    all.push((when, u32::from_le_bytes(data[4..8].try_into().unwrap_or_default()), plain));
                }
            }
            let _ = RegCloseKey(k);
        }
    }
    all.sort_by(|a, b| b.0.cmp(&a.0));
    tell(all.iter().any(|a| a.0 > 0), &format!("Windows tient déjà cette liste : {} programmes", all.len()));
    let now = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    let now = (now.dwHighDateTime as u64) << 32 | now.dwLowDateTime as u64;
    all.iter().filter(|a| a.0 > 0).take(8).for_each(|(t, n, s)| println!("        il y a {} s, {n} fois : {s}", now.saturating_sub(*t) / 10_000_000));
}

fn power() -> Result<()> {
    println!("--- veille, redémarrer, éteindre");
    unsafe {
        let mut c = SYSTEM_POWER_CAPABILITIES::default();
        let _ = GetPwrCapabilities(&mut c);
        info(&format!("cette machine : veille classique {}, veille moderne {}, veille prolongée {}", c.SystemS3, c.AoAc, c.SystemS4));
        let (t, mut id) = (my_token()?, LUID::default());
        LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut id)?;
        let p = TOKEN_PRIVILEGES { PrivilegeCount: 1, Privileges: [LUID_AND_ATTRIBUTES { Luid: id, Attributes: SE_PRIVILEGE_ENABLED }] };
        AdjustTokenPrivileges(t, false, Some(&p), 0, None, None)?;
        // Dans dix minutes, puis annulé aussitôt : la machine d'essai doit rester allumée.
        let r = InitiateShutdownW(None, None, 600, SHUTDOWN_RESTART, SHTDN_REASON_FLAG_PLANNED);
        let a = AbortSystemShutdownW(None);
        tell(r == 0 && a.is_ok(), &format!("redémarrage accepté ({r}), puis annulé ({})", a.is_ok()));
    }
    Ok(())
}

/// Une fenêtre toute simple. `full` : elle couvre l'écran, comme un jeu.
fn window(full: bool) -> Result<()> {
    unsafe extern "system" fn on(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        DefWindowProcW(h, m, w, l)
    }
    unsafe {
        let me = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?;
        let c = WNDCLASSW { lpfnWndProc: Some(on), hInstance: me.into(), lpszClassName: w!("SondeFenetre"), hbrBackground: HBRUSH(GetStockObject(DKGRAY_BRUSH).0), ..Default::default() };
        RegisterClassW(&c);
        let (w, h) = screen();
        let _h = if full {
            CreateWindowExW(WS_EX_TOPMOST, w!("SondeFenetre"), w!("Faux jeu"), WS_POPUP | WS_VISIBLE, 0, 0, w, h, None, None, Some(me.into()), None)?
        } else {
            CreateWindowExW(WINDOW_EX_STYLE(0), w!("SondeFenetre"), w!("Administrateur"), WS_OVERLAPPEDWINDOW | WS_VISIBLE, 160, 90, 700, 420, None, None, Some(me.into()), None)?
        };
        let _ = SetForegroundWindow(_h);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    }
    Ok(())
}

fn main() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let rest = args.get(1..).unwrap_or_default();
    match args.first().map(String::as_str).unwrap_or("") {
        "guetteur" => {
            let library = rest.iter().position(|a| a == "--barre").and_then(|i| rest.get(i + 1)).map(String::as_str);
            let log = rest.iter().position(|a| a == "--journal").and_then(|i| rest.get(i + 1)).cloned();
            guetteur::run(library, rest.iter().any(|a| a == "--fige"), log)?
        }
        "frappe" => type_all(rest),
        "plein" => window(true)?,
        "fenetre" => window(false)?,
        "touche" => windows_key(),
        "jeu" => game(),
        "admin" => admin()?,
        "bouton" => start_button(rest.first().map(String::as_str).unwrap_or_default()),
        "ecrans" => two_screens(rest.first().map(String::as_str).unwrap_or_default()),
        "recentes" => {
            recent();
            // Le premier bouton d'application de la barre, comme tout le monde.
            let t = std::fs::read_to_string(format!("{}\\GlassDesk\\barre.txt", std::env::var("LOCALAPPDATA").unwrap_or_default())).unwrap_or_default();
            for l in t.lines().filter(|l| l.contains("TaskListButton")).take(3) {
                let n: Vec<i32> = l[2..].split(' ').next().unwrap_or_default().split('-').filter_map(|v| v.parse().ok()).collect();
                if let [a, b] = n[..] {
                    keys(&[&format!("clic:{},{}", (a + b) / 2, screen().1 - 24)]);
                    pause(3500);
                    println!("        un clic dans la barre : {}", describe(front()));
                }
            }
            pause(1500);
            recent();
        }
        "reste" => {
            applications()?;
            recent();
            power()?;
        }
        "verre" => {
            // Quelque chose de détaillé derrière, puis notre verre par-dessus.
            let mut p = Command::new(std::env::current_exe()?.with_file_name("verre.exe")).spawn()?;
            pause(6000);
            photo("7-verre");
            let _ = p.kill();
        }
        _ => println!("quoi ?"),
    }
    Ok(())
}

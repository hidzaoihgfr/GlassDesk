//! Les dossiers en verre, sur un vrai Windows.
use super::bascule::Paper;
use super::menu::*;
use super::musique::busy;
use super::panneaux::{bright, command, mean, ready};
use super::*;
use crate::win::dossiers;
use windows::Win32::System::Com::*;

/// Là où sont les fichiers d'essai.
const PLACE: &str = "C:\\Essai de dossiers";
/// Une fenêtre de dossier, toujours au même endroit.
const AT: [i32; 4] = [60, 40, 900, 600];

fn prepare() {
    ready();
    for n in ["Musique", "Photos", "Projets"] {
        let _ = std::fs::create_dir_all(format!("{PLACE}\\{n}"));
    }
    for n in 0..24 {
        let _ = std::fs::write(format!("{PLACE}\\Note {n:02}.txt"), "bonjour");
    }
}
/// Les fenêtres de dossiers ouvertes.
fn folders() -> Vec<HWND> {
    unsafe extern "system" fn one(h: HWND, to: LPARAM) -> windows::core::BOOL {
        let mut b = [0u16; 32];
        GetClassNameW(h, &mut b);
        if win::text(&b) == "CabinetWClass" && IsWindowVisible(h).as_bool() {
            (*(to.0 as *mut Vec<HWND>)).push(h);
        }
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    let _ = unsafe { EnumWindows(Some(one), LPARAM(&mut v as *mut _ as isize)) };
    v
}
fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}
/// Ce que dit Windows : le fond de cette fenêtre est-il celui du verre ?
fn is_glass(h: HWND) -> bool {
    use windows::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE};
    let mut v = 0i32;
    unsafe { DwmGetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &mut v as *mut _ as *mut _, 4) }.is_ok() && v == 3
}
fn place(h: HWND) {
    let [x, y, w, t] = AT;
    unsafe {
        let _ = MoveWindow(h, x, y, w, t, true);
        SwitchToThisWindow(h, true);
    }
    go(20, 690);
    pause(700);
}
/// Ouvre un dossier. Renvoie sa fenêtre, et le temps qu'elle a mis.
fn open_folder(what: &str) -> Result<(HWND, Duration)> {
    let old = folders();
    std::process::Command::new("explorer.exe").arg(what).spawn()?;
    wait_new(&old)
}
/// Attend que tout y soit dessiné, la liste comme le haut.
fn settle(h: HWND) {
    until(10, || part(h, "SHELLDLL_DefView").right > 0 && part(h, "Microsoft.UI.Content.DesktopChildSiteBridge").right > 0);
    pause(3000);
}
/// Rien entre ce dossier et la couleur vive : ces machines ouvrent parfois une fenêtre de trop.
fn clear_behind(h: HWND, red: &Paper) {
    let _ = unsafe { SetWindowPos(red.window(), Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE) };
    pause(500);
}
fn wait_new(old: &[HWND]) -> Result<(HWND, Duration)> {
    let mut new = HWND::default();
    let t = until(20, || {
        new = folders().into_iter().find(|h| !old.contains(h)).unwrap_or_default();
        !new.is_invalid()
    });
    Ok((new, t.context("aucune fenêtre de dossier ne s'ouvre")?))
}
fn close(h: HWND) {
    let _ = unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    until(6, || !unsafe { IsWindow(Some(h)) }.as_bool());
}
/// La place d'un morceau de cette fenêtre, d'après son genre.
fn part(h: HWND, class: &str) -> RECT {
    unsafe fn find(h: HWND, class: &str) -> Option<HWND> {
        let mut k = GetWindow(h, GW_CHILD).ok()?;
        loop {
            let mut b = [0u16; 64];
            GetClassNameW(k, &mut b);
            if win::text(&b) == class && IsWindowVisible(k).as_bool() {
                return Some(k);
            }
            if let Some(f) = find(k, class) {
                return Some(f);
            }
            k = GetWindow(k, GW_HWNDNEXT).ok()?;
        }
    }
    let mut r = RECT::default();
    unsafe {
        if let Some(k) = find(h, class) {
            let _ = GetWindowRect(k, &mut r);
        }
    }
    r
}

/// Les couleurs d'une fenêtre : le haut, la bande de l'adresse, les commandes, le volet, la liste là où elle est vide, et tout en bas.
struct Look {
    i: image::RgbImage,
    spots: [[f32; 3]; 6],
    /// Le plus clair des textes de la liste.
    text: f32,
}
fn look(h: HWND, name: &str) -> Look {
    let i = photo(name);
    let (list, tree) = (part(h, "SHELLDLL_DefView"), part(h, "SysTreeView32"));
    let mut r = RECT::default();
    let _ = unsafe { GetWindowRect(h, &mut r) };
    let spot = |x: i32, y: i32| mean(&i, RECT { left: x - 8, top: y - 3, right: x + 8, bottom: y + 3 });
    let mid = (r.left + r.right) / 2;
    let spots = [spot(mid, r.top + 16), spot(r.left + 234, r.top + 45), spot(r.right - 180, r.top + 112), spot(tree.left + 14, tree.top + 76), spot(list.right - 60, list.bottom - 30), spot(mid, list.bottom + 12)];
    let text = (list.top + 30..list.top + 150).flat_map(|y| (list.left + 30..list.left + 90).map(move |x| (x, y))).filter_map(|(x, y)| i.get_pixel_checked(x as u32, y as u32)).map(|p| p.0.iter().map(|v| *v as f32).sum::<f32>() / 3.0).fold(0.0, f32::max);
    Look { i, spots, text }
}
impl Look {
    fn say(&self) -> String {
        self.spots.iter().map(|s| format!("{:02x}{:02x}{:02x}", s[0] as u8, s[1] as u8, s[2] as u8)).collect::<Vec<_>>().join(" ")
    }
    /// Derrière, tout est rouge : combien d'endroits le laissent passer ?
    fn red(&self) -> usize {
        self.spots.iter().filter(|s| s[0] > s[1] + 14.0 && s[0] > s[2] + 14.0).count()
    }
    /// Toujours sombre, même devant une couleur vive ?
    fn is_dark(&self) -> bool {
        self.spots.iter().all(|s| s.iter().all(|v| *v < 120.0))
    }
    /// La part de la fenêtre qui n'est plus la même, sur cent.
    fn apart(&self, other: &Look) -> f32 {
        let [x, y, w, t] = AT;
        let (mut n, mut all) = (0, 0);
        for y in y + 4..y + t - 12 {
            for x in x + 12..x + w - 12 {
                let (a, b) = (self.i.get_pixel(x as u32, y as u32), other.i.get_pixel(x as u32, y as u32));
                n += a.0.iter().zip(&b.0).any(|(a, b)| a.abs_diff(*b) > 20) as usize;
                all += 1;
            }
        }
        n as f32 * 100.0 / all as f32
    }
}
fn is_up(h: HWND) -> bool {
    unsafe { IsWindow(Some(h)) }.as_bool()
}
fn with_folders(on: bool) -> Arc<Shared> {
    let shared = settings(Look_::Island, true);
    shared.config.lock().folders = on;
    shared
}
use crate::config::Look as Look_;

pub fn run(part: &str) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    prepare();
    // Une couleur vive derrière : ce qui la laisse passer est du verre.
    let red = Paper::new("Mire", 0x2020E0, [0, 0, 1024, 720]);
    red.come();
    match part {
        "secours" => rescue(&red),
        _ => glass(&red),
    }
}

// ---------------- Le verre ----------------

fn glass(red: &Paper) -> Result<()> {
    let (h, _) = open_folder(PLACE)?;
    settle(h);
    place(h);
    clear_behind(h, red);
    let theirs = look(h, "300-celui-de-windows");
    info(&format!("celui de Windows : {}, texte {:.0}", theirs.say(), theirs.text));
    check(theirs.red() == 0 && !is_glass(h), "sans GlassDesk, rien ne passe");

    let shared = with_folders(true);
    let desk = Desk::start(shared.clone());
    let t = until(25, || is_glass(h));
    pause(1500);
    go(20, 690);
    let ours = look(h, "301-en-verre");
    check(t.is_some() && ours.red() == 6, &format!("un dossier déjà ouvert passe en verre en {t:?} : {} endroits sur 6 laissent passer le rouge, {}", ours.red(), ours.say()));
    check(ours.is_dark() && ours.text > 200.0, &format!("le verre reste sombre, et les textes se lisent : {:.0}", ours.text));

    // Éteint, puis rallumé.
    shared.config.lock().folders = false;
    desk.dress();
    let t = until(10, || !is_glass(h));
    pause(1500);
    let back = look(h, "307-interrupteur-eteint");
    let far = back.apart(&theirs);
    check(t.is_some() && back.red() == 0 && far < 1.5, &format!("éteint, celui de Windows revient en {t:?}, identique à {far:.2} % près : {}", back.say()));
    shared.config.lock().folders = true;
    desk.dress();
    let t = until(10, || is_glass(h));
    pause(1500);
    let again = look(h, "308-rallume");
    check(t.is_some() && again.red() == 6, &format!("rallumé, il revient en {t:?} : {} sur 6", again.red()));

    // Une ligne choisie : une plaque aux bords lumineux, et toujours le même texte.
    let list = part(h, "SHELLDLL_DefView");
    click(list.left + 90, list.top + 95, false);
    pause(500);
    go(list.left + 90, list.top + 151);
    pause(300);
    let chosen = look(h, "302-choisie-et-survolee");
    let clear = |i: &image::RgbImage, x: i32, y: i32| mean(i, RECT { left: x, top: y, right: x + 60, bottom: y + 1 }).iter().sum::<f32>() / 3.0;
    let best = |i: &image::RgbImage, y: i32| (y - 16..y).map(|y| clear(i, list.left + 300, y)).fold(0.0, f32::max);
    let (edge, over, bare) = (best(&chosen.i, list.top + 92), best(&chosen.i, list.top + 148), best(&ours.i, list.top + 92));
    check(edge > bare + 30.0, &format!("la ligne choisie a son liseré : {edge:.0}, contre {bare:.0} ailleurs, et {over:.0} sous la souris"));

    // Plus devant, le verre reste du verre.
    red.come();
    clear_behind(h, red);
    pause(900);
    let away = look(h, "303-plus-devant");
    check(front() != h && away.red() == 6, &format!("plus devant, il reste en verre : {} sur 6, {}", away.red(), away.say()));

    // Agrandie, puis avec un nouvel onglet : l'accueil, dessiné autrement.
    let _ = unsafe { ShowWindow(h, SW_MAXIMIZE) };
    unsafe { SwitchToThisWindow(h, true) };
    pause(1500);
    photo("304-agrandie");
    keys("ctrl+t");
    pause(3000);
    photo("305-nouvel-onglet");
    let _ = unsafe { ShowWindow(h, SW_RESTORE) };
    place(h);
    clear_behind(h, red);
    let home = look(h, "306-accueil");
    check(home.red() >= 5 && home.is_dark(), &format!("l'accueil aussi est en verre : {} sur 6, {}", home.red(), home.say()));
    keys("ctrl+w");
    pause(1200);

    close(h);

    // Un dossier qui s'ouvre, des deux façons : par l'explorateur de la barre, et dans un programme à part.
    red.come();
    let old = folders();
    keys("win+e");
    let (h, t) = wait_new(&old)?;
    let g = soon(4000, || is_glass(h));
    let same = Some(pid(h)) == barre::explorer();
    pause(1500);
    place(h);
    clear_behind(h, red);
    let l = look(h, "309-touche-windows-e");
    check(g.is_some() && l.red() >= 5, &format!("Windows + E : ouvert en {t:?}, en verre {g:?} ms après, dans l'explorateur de la barre : {same} ; {} sur 6", l.red()));
    close(h);
    let (h, t) = open_folder(PLACE)?;
    let g = soon(4000, || is_glass(h));
    pause(1200);
    place(h);
    clear_behind(h, red);
    let l = look(h, "310-a-part");
    check(g.is_some() && l.red() == 6, &format!("dans un programme à part : ouvert en {t:?}, en verre {g:?} ms après ; {} sur 6", l.red()));

    // Windows en clair : ses textes sont noirs, le verre attend.
    bright(true);
    pause(1500);
    let light = look(h, "311-windows-en-clair");
    check(!is_glass(h) && light.red() == 0 && light.spots[4].iter().all(|v| *v > 200.0), &format!("Windows en clair, les dossiers restent ceux de Windows : {}", light.say()));
    bright(false);
    let t = until(10, || is_glass(h));
    pause(1800);
    clear_behind(h, red);
    let dark = look(h, "312-de-nouveau-en-sombre");
    check(t.is_some() && dark.red() == 6 && dark.text > 200.0, &format!("de nouveau en sombre, le verre revient en {t:?} : {} sur 6, texte {:.0}", dark.red(), dark.text));
    close(h);

    // Le Panneau de configuration s'ouvre dans la même sorte de fenêtre, mais reste le sien.
    if let Ok((h, _)) = open_folder("shell:ControlPanelFolder") {
        pause(2500);
        photo("313-panneau-de-configuration");
        check(!is_glass(h), "le Panneau de configuration reste celui de Windows");
        close(h);
    }

    // GlassDesk se ferme.
    let (h, _) = open_folder(PLACE)?;
    until(5, || is_glass(h));
    place(h);
    desk.close();
    let t = until(5, || !is_glass(h));
    pause(1500);
    let bye = look(h, "314-glassdesk-ferme");
    check(t.is_some() && bye.red() == 0, &format!("GlassDesk fermé, celui de Windows revient en {t:?} : {}", bye.say()));
    close(h);
    Ok(())
}

// ---------------- Tout ce qui peut mal tourner ----------------

/// Un explorateur tout neuf. Renvoie le temps qu'il a mis à revenir.
fn renew() -> Result<Duration> {
    let (old, t) = (barre::explorer(), Instant::now());
    kill(&["explorer.exe"]);
    let back = || barre::explorer().is_some_and(|p| Some(p) != old) && barre::is_drawn();
    if until(8, back).is_none() {
        let _ = std::process::Command::new("explorer.exe").spawn();
        until(30, back).context("l'explorateur n'est pas revenu")?;
    }
    let t = t.elapsed();
    pause(5000);
    tidy();
    Ok(t)
}

fn rescue(red: &Paper) -> Result<()> {
    let bar = barre::explorer();
    let (h, _) = open_folder(PLACE)?;
    settle(h);
    place(h);
    clear_behind(h, red);
    let theirs = look(h, "320-celui-de-windows");
    // Arrêté net, sans pouvoir ranger.
    let mut all = vec![];
    for n in 0..3 {
        let mut p = std::process::Command::new(std::env::current_exe()?).arg("--essai-menu-seul").stdout(std::process::Stdio::null()).spawn()?;
        let on = until(25, || is_glass(h));
        pause(1200);
        let a = look(h, &format!("{}-un-autre", 321 + n)).red();
        let _ = p.kill();
        let _ = p.wait();
        let off = until(6, || !is_glass(h));
        pause(1500);
        let far = look(h, &format!("{}-arrete-net", 331 + n)).apart(&theirs);
        all.push((on.is_some() && a == 6 && off.is_some() && far < 1.5, a, (far * 100.0).round() / 100.0));
    }
    check(all.iter().all(|g| g.0), &format!("trois GlassDesk arrêtés net, celui de Windows revient : {all:?}"));

    // Allumé et éteint encore et encore, pendant qu'on s'en sert.
    let shared = with_folders(true);
    let desk = Desk::start(shared.clone());
    until(20, || is_glass(h));
    let list = part(h, "SHELLDLL_DefView");
    for n in 0..16 {
        shared.config.lock().folders = n % 2 == 1;
        desk.dress();
        pause(if n % 3 == 0 { 40 } else { 420 });
        click(list.left + 90, list.top + 40 + 20 * n, false);
        go(list.left + 300, 130);
    }
    let t = until(8, || is_glass(h));
    pause(1500);
    let l = look(h, "340-apres-seize-coups");
    check(is_up(h) && t.is_some() && l.red() == 6, &format!("après seize coups d'interrupteur : debout {}, {} sur 6", is_up(h), l.red()));
    close(h);

    check(barre::explorer() == bar, &format!("l'explorateur n'est jamais tombé : {bar:?}, puis {:?}", barre::explorer()));
    desk.close();

    // Ce qui reste en mémoire après chaque dossier fermé. D'abord dans un explorateur tout neuf, où la bibliothèque n'est jamais entrée :
    // une fois dedans, même éteinte, elle pourrait être la cause.
    renew()?;
    let weight = || barre::explorer().map_or(0, |p| command(&format!("powershell -NoProfile -Command \"[int]((Get-Process -Id {p}).PrivateMemorySize64 / 1MB)\"")).trim().parse::<i64>().unwrap_or_default());
    let turns = |n: usize, glass: bool| {
        let done = (0..n)
            .filter(|_| {
                let old = folders();
                keys("win+e");
                let Ok((h, _)) = wait_new(&old) else { return false };
                let ok = soon(if glass { 4000 } else { 1 }, || is_glass(h)).is_some();
                pause(700);
                close(h);
                ok == glass
            })
            .count();
        pause(1500);
        (weight(), done)
    };
    let (a, _) = turns(4, false);
    let (b, plain) = turns(12, false);
    let desk = Desk::start(shared.clone());
    pause(4000);
    let bar = barre::explorer();
    let (c, _) = turns(4, true);
    let (d, glass) = turns(12, true);
    check(plain == 12 && glass == 12 && d - c < (b - a).max(0) + 30, &format!("douze dossiers ouverts et fermés : {a} Mo puis {b} sans verre, {c} puis {d} en verre ({plain} et {glass} fois)"));
    check(barre::explorer() == bar, &format!("l'explorateur n'est pas tombé : {bar:?}, puis {:?}", barre::explorer()));

    // Fermés à peine ouverts, de plus en plus tard : pendant que la bibliothèque les découvre, ou juste après.
    let quick = (0..16u64)
        .filter(|k| {
            let old = folders();
            keys("win+e");
            let Ok((h, _)) = wait_new(&old) else { return false };
            pause(k * 25);
            // Ctrl + W ferme sans prévenir de la même façon que la croix.
            if k % 3 == 2 && unsafe { GetForegroundWindow() } == h {
                keys("ctrl+w");
                if until(4, || !unsafe { IsWindow(Some(h)) }.as_bool()).is_some() {
                    return true;
                }
            }
            close(h);
            !unsafe { IsWindow(Some(h)) }.as_bool()
        })
        .count();
    pause(3000);
    check(quick == 16 && barre::explorer() == bar, &format!("fermés à peine ouverts, {quick} fois sur 16 : l'explorateur est debout, {bar:?} puis {:?}", barre::explorer()));

    // Au repos, rien ne travaille.
    let (h, _) = open_folder(PLACE)?;
    until(5, || is_glass(h));
    place(h);
    // Un dossier tout juste ouvert cherche encore des images et des nouvelles.
    pause(8000);
    let pids = [pid(h), std::process::id()];
    let (a, t) = (pids.map(busy), Instant::now());
    pause(6000);
    let (b, t) = (pids.map(busy), t.elapsed().as_secs_f32());
    let of = [0, 1].map(|i| (b[i] - a[i]) / t * 100.0);
    check(of[0] < 3.0 && of[1] < 6.0, &format!("au repos : le dossier {:.1} %, GlassDesk {:.1} % d'un cœur", of[0], of[1]));
    close(h);

    // L'explorateur redémarre : les dossiers suivants sont en verre aussi.
    let t = renew()?;
    let old = folders();
    keys("win+e");
    let (h, _) = wait_new(&old)?;
    let g = soon(8000, || is_glass(h));
    pause(1500);
    place(h);
    photo("341-explorateur-relance");
    check(g.is_some(), &format!("l'explorateur relancé en {t:?}, les dossiers sont en verre {g:?} ms après leur ouverture"));
    close(h);
    desk.close();
    Ok(())
}

/// La version d'après prend la place ici aussi, sans fermer les dossiers ouverts.
pub fn next(library: &Path) -> Result<()> {
    let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    prepare();
    let desk = Desk::start(with_folders(true));
    let (h, _) = open_folder(PLACE)?;
    let a = until(20, || is_glass(h));
    desk.close();
    let b = until(5, || !is_glass(h));
    dossiers::give_way();
    let p = pid(h);
    let c = until(5, || !dossiers::is_in(p));
    dossiers::enter_next(library, h)?;
    let d = until(8, || dossiers::is_next_in(p) && is_glass(h));
    pause(1200);
    place(h);
    photo("36-dossiers-la-suivante");
    check(a.is_some() && b.is_some() && c.is_some() && d.is_some() && is_up(h), &format!("dossiers : en verre en {a:?}, rendus en {b:?}, l'ancienne bibliothèque part en {c:?}, la suivante prend la place en {d:?}"));
    close(h);
    Ok(())
}

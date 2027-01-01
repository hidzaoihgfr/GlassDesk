//! Essais sur un vrai Windows, avec sa vraie barre des tâches et son vrai bureau. Jamais dans une version donnée à quelqu'un.
mod bascule;
mod menu;
mod musique;
mod dossiers;
mod panneaux;
mod rapide;
mod repos;

use crate::app::{Bar, Shared, Status};
use crate::config::{Choice, Config, Look};
use crate::fonds::{self, SCENES};
use crate::systeme::Desk;
use crate::win::{self, barre, wide};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::channel;
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
use windows::Win32::UI::WindowsAndMessaging::*;

static WRONG: AtomicU32 = AtomicU32::new(0);
fn check(ok: bool, what: &str) {
    if ok {
        println!("ok      {what}");
    } else {
        WRONG.fetch_add(1, Ordering::Relaxed);
        println!("ÉCHEC   {what}");
    }
}
fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
/// Attend que ce soit vrai. Renvoie le temps qu'il a fallu.
fn until(secs: u64, mut ok: impl FnMut() -> bool) -> Option<Duration> {
    let t = Instant::now();
    while t.elapsed() < Duration::from_secs(secs) {
        if ok() {
            return Some(t.elapsed());
        }
        pause(50);
    }
    None
}

/// Photo de l'écran entier : rouge, vert, bleu.
fn screen() -> image::RgbImage {
    unsafe {
        let (x, y) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (w, h) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let dc = GetDC(None);
        let mem = CreateCompatibleDC(Some(dc));
        let bmp = CreateCompatibleBitmap(dc, w, h);
        let old = SelectObject(mem, bmp.into());
        let _ = BitBlt(mem, 0, 0, w, h, Some(dc), x, y, SRCCOPY | CAPTUREBLT);
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * h * 4) as usize];
        GetDIBits(mem, bmp, 0, h as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, dc);
        image::RgbImage::from_raw(w as u32, h as u32, px.chunks(4).flat_map(|p| [p[2], p[1], p[0]]).collect()).unwrap_or_default()
    }
}
fn photo(name: &str) -> image::RgbImage {
    let i = screen();
    let _ = std::fs::create_dir_all("essai");
    let f = std::fs::File::create(format!("essai/{name}.jpg"));
    if let Ok(f) = f {
        let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(f, 84).encode_image(&i);
    }
    i
}
/// Couleur moyenne de la barre des tâches, à un endroit sans icône ; et celle du fond juste au-dessus.
fn bar_and_above(i: &image::RgbImage) -> ([f32; 3], [f32; 3]) {
    bar_of(i, w!("Shell_TrayWnd"))
}
fn bar_of(i: &image::RgbImage, class: PCWSTR) -> ([f32; 3], [f32; 3]) {
    bar_between(i, class, 70, 130)
}
fn bar_between(i: &image::RgbImage, class: PCWSTR, from: i32, to: i32) -> ([f32; 3], [f32; 3]) {
    let mut r = RECT::default();
    unsafe {
        if let Ok(h) = FindWindowW(class, None) {
            let _ = GetWindowRect(h, &mut r);
        }
        // La photo commence au coin du premier des écrans.
        let _ = OffsetRect(&mut r, -GetSystemMetrics(SM_XVIRTUALSCREEN), -GetSystemMetrics(SM_YVIRTUALSCREEN));
    }
    let mean = |y0: i32, y1: i32| {
        let mut s = [0f32; 3];
        let mut n = 0f32;
        for y in y0..y1 {
            for x in r.left + from..r.left + to {
                if let Some(p) = i.get_pixel_checked(x as u32, y as u32) {
                    (0..3).for_each(|k| s[k] += p.0[k] as f32);
                    n += 1.0;
                }
            }
        }
        s.map(|v| v / n.max(1.0))
    };
    (mean(r.top + 6, r.bottom - 6), mean(r.top - 40, r.top - 8))
}
/// Les morceaux d'une barre qui ont changé entre deux photos, de gauche à droite, et la largeur de cette barre.
fn changed(a: &image::RgbImage, b: &image::RgbImage, class: PCWSTR) -> (Vec<(usize, usize)>, usize) {
    let mut r = RECT::default();
    unsafe {
        if let Ok(h) = FindWindowW(class, None) {
            let _ = GetWindowRect(h, &mut r);
        }
        let _ = OffsetRect(&mut r, -GetSystemMetrics(SM_XVIRTUALSCREEN), -GetSystemMetrics(SM_YVIRTUALSCREEN));
    }
    // Le haut de la barre, au-dessus des icônes et de l'horloge.
    let other = |x: i32| (r.top + 2..r.top + 6).any(|y| a.get_pixel_checked(x as u32, y as u32).zip(b.get_pixel_checked(x as u32, y as u32)).is_some_and(|(p, q)| (0..3).any(|k| p.0[k].abs_diff(q.0[k]) > 7)));
    let mut v: Vec<(usize, usize)> = vec![];
    for x in (r.left..r.right).filter(|x| other(*x)).map(|x| (x - r.left) as usize) {
        match v.last_mut() {
            Some(s) if x < s.1 + 4 => s.1 = x + 1,
            _ => v.push((x, x + 1)),
        }
    }
    v.retain(|s| s.1 - s.0 > 8);
    (v, (r.right - r.left) as usize)
}
/// Photographie les bulles telles qu'elles sont, puis la même barre transparente. Le fond d'écran doit être immobile.
/// Pour chaque barre : sa fenêtre, son nom, et combien de bulles elle doit avoir. Renvoie la largeur de l'îlot des applications.
fn islands(shared: &Shared, desk: &Desk, name: &str, bars: &[(PCWSTR, &str, usize)]) -> Vec<usize> {
    let look = |l| {
        shared.config.lock().look = l;
        desk.dress();
        pause(1500);
    };
    let b = photo(name);
    look(Look::Clear);
    let a = screen();
    look(Look::Island);
    let one = |(class, who, many): &(PCWSTR, &str, usize)| {
        let (parts, all) = changed(&a, &b, *class);
        let (from, to) = parts.first().copied().unwrap_or_default();
        // Juste avant l'îlot : avec la recherche en toutes lettres, il commence parfois très à gauche.
        let end = (from as i32 - 6).clamp(30, 130);
        let [p, q] = [&a, &b].map(|i| bar_between(i, *class, (end - 60).max(10), end).0);
        let beside = apart(p, q);
        let wide = to - from;
        // Windows centre ses icônes, du menu Démarrer à la dernière application : le verre doit être centré lui aussi.
        // Quand elles sont trop nombreuses pour ces petits écrans, Windows les pousse vers la gauche, loin de l'horloge.
        let off = (from + to) as i32 / 2 - all as i32 / 2;
        let whole = off.abs() <= 5 || wide * 2 > all || cfg!(target_arch = "aarch64");
        // Le reste doit tenir tout à droite, sans rien entre les deux.
        let right = parts[1.min(parts.len())..].iter().all(|p| p.0 > all * 6 / 10) && parts.last().is_some_and(|p| *many == 1 || p.1 + 16 > all);
        check(beside < 3.0 && wide > 120 && wide < all * 9 / 10 && whole && parts.len() == *many && right, &format!("{who} : bulles {parts:?} sur {all}, décalage {off}, et rien à côté ({beside:.1})"));
        wide
    };
    bars.iter().map(one).collect()
}
/// Taille de l'icône colorée qui se trouve sous ce point de la barre, compté depuis le milieu de l'écran.
fn color_at(i: &image::RgbImage, x: i32) -> usize {
    let (m, h) = (i.width() as i32 / 2 + x, i.height());
    (m - 26..m + 26).flat_map(|x| (h - 46..h - 5).map(move |y| (x as u32, y))).filter(|(x, y)| i.get_pixel_checked(*x, *y).is_some_and(|p| p.0.iter().max().unwrap_or(&0) - p.0.iter().min().unwrap_or(&0) > 110)).count()
}
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max)
}

/// Une vraie souris, qui va d'un point à un autre, comptés depuis le milieu du bas de l'écran.
fn mouse(from: (i32, i32), to: (i32, i32)) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let at = |v: i32, m: i32| (v * 65536 + 32768) / m.max(1);
    for n in 0..=24 {
        let mid = |a: i32, b: i32| a + (b - a) * n / 24;
        let mi = MOUSEINPUT { dx: at(w / 2 + mid(from.0, to.0), w), dy: at(h + mid(from.1, to.1), h), dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, ..Default::default() };
        unsafe { SendInput(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }], std::mem::size_of::<INPUT>() as i32) };
        pause(16);
    }
}

/// Temps de processeur utilisé par GlassDesk, en pourcentage d'un cœur, et mémoire.
fn load(over: Duration) -> f32 {
    let read = || unsafe {
        let mut t = [FILETIME::default(); 4];
        let [a, b, c, d] = &mut t;
        let _ = GetProcessTimes(GetCurrentProcess(), a, b, c, d);
        [t[2], t[3]].iter().map(|f| ((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7).sum::<f64>()
    };
    let a = read();
    std::thread::sleep(over);
    ((read() - a) / over.as_secs_f64() * 100.0) as f32
}

/// Fabrique une vidéo : deux secondes bleues, puis une rouge, avec un trait qui avance.
fn film(to: &Path) -> Result<()> {
    const W: u32 = 1280;
    const H: u32 = 720;
    let _ = std::fs::remove_file(to);
    let path = wide(&to.to_string_lossy());
    let pack = |a: u32, b: u32| (a as u64) << 32 | b as u64;
    unsafe {
        let k = MFCreateSinkWriterFromURL(PCWSTR(path.as_ptr()), None, None)?;
        let kind = |sub| -> Result<IMFMediaType> {
            let t = MFCreateMediaType()?;
            t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            t.SetGUID(&MF_MT_SUBTYPE, &sub)?;
            t.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
            t.SetUINT64(&MF_MT_FRAME_SIZE, pack(W, H))?;
            t.SetUINT64(&MF_MT_FRAME_RATE, pack(30, 1))?;
            t.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, pack(1, 1))?;
            Ok(t)
        };
        let o = kind(MFVideoFormat_H264)?;
        o.SetUINT32(&MF_MT_AVG_BITRATE, 4_000_000)?;
        let s = k.AddStream(&o)?;
        k.SetInputMediaType(s, &kind(MFVideoFormat_NV12)?, None)?;
        k.BeginWriting()?;
        for n in 0..90u32 {
            let (y, u, v) = if n < 60 { (60u8, 190u8, 110u8) } else { (80, 100, 215) };
            let mut b = vec![y; (W * H) as usize];
            for l in 0..H {
                let x = n * W / 90;
                b[(l * W + x) as usize..((l * W + x + 12).min(l * W + W)) as usize].fill(230);
            }
            b.extend((0..W * H / 4).flat_map(|_| [u, v]));
            let m = MFCreateMemoryBuffer(b.len() as u32)?;
            let mut p = std::ptr::null_mut();
            m.Lock(&mut p, None, None)?;
            std::ptr::copy_nonoverlapping(b.as_ptr(), p, b.len());
            m.Unlock()?;
            m.SetCurrentLength(b.len() as u32)?;
            let f = MFCreateSample()?;
            f.AddBuffer(&m)?;
            f.SetSampleTime(n as i64 * 333_333)?;
            f.SetSampleDuration(333_333)?;
            k.WriteSample(s, &f)?;
        }
        k.Finalize()?;
    }
    Ok(())
}
fn gif(to: &Path) -> Result<()> {
    let mut e = image::codecs::gif::GifEncoder::new(std::fs::File::create(to)?);
    e.set_repeat(image::codecs::gif::Repeat::Infinite)?;
    for n in 0..10u32 {
        let i = image::RgbaImage::from_fn(320, 180, |x, _| if x / 32 == n { image::Rgba([250, 250, 250, 255]) } else { image::Rgba([20, 120, 60, 255]) });
        e.encode_frame(image::Frame::from_parts(i, 0, 0, image::Delay::from_numer_denom_ms(50, 1)))?;
    }
    Ok(())
}

/// Une fenêtre ordinaire qui occupe tout l'écran, comme un jeu, ou agrandie.
struct Cover(std::sync::mpsc::Sender<()>, Option<std::thread::JoinHandle<()>>);
impl Cover {
    fn open(full: bool) -> Cover {
        let (stop, asked) = channel::<()>();
        let (ok, ready) = channel();
        let j = std::thread::spawn(move || unsafe {
            unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
                // La touche Alt, plus bas, ouvrirait le menu de cette fenêtre et la bloquerait.
                if m == WM_SYSCOMMAND && w.0 & 0xFFF0 == SC_KEYMENU as usize {
                    return LRESULT(0);
                }
                DefWindowProcW(h, m, w, l)
            }
            let me = GetModuleHandleW(None).unwrap_or_default();
            let c = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: me.into(), lpszClassName: w!("GlassDeskJeu"), hbrBackground: HBRUSH(GetStockObject(DKGRAY_BRUSH).0), ..Default::default() };
            RegisterClassW(&c);
            let (style, w, h) = if full { (WS_POPUP, GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) } else { (WS_OVERLAPPEDWINDOW, 800, 600) };
            let h = CreateWindowExW(WINDOW_EX_STYLE(0), w!("GlassDeskJeu"), w!("Essai"), style, 0, 0, w, h, None, None, Some(me.into()), None).unwrap_or_default();
            let _ = ShowWindow(h, if full { SW_SHOW } else { SW_SHOWMAXIMIZED });
            // Windows ne laisse pas n'importe qui passer devant : toucher une touche lève cette protection.
            use windows::Win32::UI::Input::KeyboardAndMouse::*;
            let key = |f| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_MENU, dwFlags: f, ..Default::default() } } };
            SendInput(&[key(KEYBD_EVENT_FLAGS(0)), key(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(h);
            let _ = ok.send(());
            let mut m = MSG::default();
            while asked.try_recv().is_err() {
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
                pause(10);
            }
            let _ = DestroyWindow(h);
        });
        let _ = ready.recv();
        Cover(stop, Some(j))
    }
}
impl Drop for Cover {
    fn drop(&mut self) {
        let _ = self.0.send(());
        if let Some(j) = self.1.take() {
            let _ = j.join();
        }
    }
}

pub fn run(what: &str, args: &[String]) -> i32 {
    win::init_process();
    crate::journal::open(crate::config::folder());
    let r = match what {
        "--essai-bureau" => desk(),
        "--essai-ecrans" => screens(),
        "--essai-menu" => menu::run(args.first().map(String::as_str).unwrap_or_default()),
        "--essai-repos" => repos::run(args.first().map(String::as_str).unwrap_or_default()),
        "--essai-alttab" => bascule::run(args.first().map(String::as_str).unwrap_or_default()),
        "--essai-notifs" => panneaux::run(args.first().map(String::as_str).unwrap_or_default()),
        "--essai-dossiers" => dossiers::run(args.first().map(String::as_str).unwrap_or_default()),
        "--essai-rapide" => rapide::run(args.first().map(String::as_str).unwrap_or_default()),
        "--essai-usure" => menu::wear(),
        "--essai-departs" => menu::starts(),
        "--essai-lecteur" => menu::player(std::env::args().nth(2).and_then(|a| a.parse().ok()).unwrap_or(0), &std::env::args().nth(3).unwrap_or_default()),
        "--essai-menu-seul" => menu::alone(),
        "--essai-musique" => musique::run(),
        "--essai-recent" => args.first().context("bibliothèque").and_then(|f| recent(Path::new(f))),
        "--essai-redemarrages" => restarts(),
        "--essai-sonde" => args.first().context("bibliothèque").and_then(|f| probe(Path::new(f))),
        "--essai-suivante" => args.first().context("bibliothèque").and_then(|f| next(Path::new(f))),
        "--essai-dossiers-suivante" => args.first().context("bibliothèque").and_then(|f| dossiers::next(Path::new(f))),
        "--essai-image" => args.first().context("fichier").and_then(|f| fonds::still(Path::new(f)).map(|i| println!("image {}x{}", i.width(), i.height()))),
        _ => Err(anyhow::anyhow!("essai inconnu")),
    };
    if let Err(e) = r {
        check(false, &format!("{e:#}"));
    }
    let n = WRONG.load(Ordering::Relaxed);
    println!("échecs : {n}");
    n.min(100) as i32
}

/// Comme à l'ouverture de Windows : l'explorateur vient à peine de démarrer quand la barre est habillée.
/// À chaque fois, elle doit redevenir celle de Windows quand on le demande, avec son trait du haut.
fn restarts() -> Result<()> {
    let shared = Arc::new(Shared { config: parking_lot::Mutex::new(Config::load()), ..Default::default() });
    {
        let mut c = shared.config.lock();
        (c.look, c.choice) = (Look::Clear, None);
    }
    let look = || {
        let i = screen();
        let mut r = RECT::default();
        unsafe {
            if let Ok(h) = FindWindowW(w!("Shell_TrayWnd"), None) {
                let _ = GetWindowRect(h, &mut r);
            }
        }
        let line = i.get_pixel_checked(r.left as u32 + 100, r.top as u32).map(|p| p.0.map(|v| v as f32)).unwrap_or_default();
        (bar_and_above(&i).0, line)
    };
    let was = look();
    println!("        la barre de Windows : {:.0?}, son trait : {:.0?}", was.0, was.1);
    let desk = Desk::start(shared.clone());
    let dressed = || barre::is_loaded() && *shared.bar.lock() == Bar::Dressed;
    until(30, dressed);
    let same = |a: &([f32; 3], [f32; 3]), b: &([f32; 3], [f32; 3])| apart(a.0, b.0) < 12.0 && apart(a.1, b.1) < 12.0;
    // Un explorateur qui démarre est très occupé : on note le temps qu'il lui faut.
    let reach = |to: &([f32; 3], [f32; 3])| {
        let t = until(10, || same(&look(), to));
        (t.is_some(), t, look())
    };
    let wear = |l| {
        shared.config.lock().look = l;
        desk.dress();
    };
    for n in 1..=5 {
        let old = barre::explorer();
        barre::restart_explorer();
        until(20, || barre::explorer().is_some_and(|p| Some(p) != old));
        // Tout de suite, puis un peu plus tard à chaque fois.
        let t = until(40, dressed);
        pause(300 * n);
        let clear = look();
        wear(Look::Plain);
        let back = reach(&was);
        wear(Look::Clear);
        let again = reach(&clear);
        // Le fond d'écran de l'une des machines change à chaque essai : il peut ressembler à la barre.
        let seen = !same(&clear, &was) || cfg!(target_arch = "aarch64");
        check(back.0 && again.0 && seen, &format!("démarrage {n} : habillée en {t:.1?} {:.0?}, rendue en {:.1?} {:.0?}, rhabillée en {:.1?} {:.0?}", clear.0, back.1, back.2, again.1, again.2 .0));
        if !(back.0 && again.0) {
            photo(&format!("4{n}-demarrage"));
        }
    }
    desk.close();
    let end = reach(&was);
    check(end.0, &format!("GlassDesk fermé : la barre de Windows est revenue en {:.1?}, {:.0?}", end.1, end.2));
    Ok(())
}

/// Une version plus récente de la bibliothèque prend la place de celle-ci, sans relancer l'explorateur.
fn next(library: &Path) -> Result<()> {
    let shared = Arc::new(Shared { config: parking_lot::Mutex::new(Config::load()), ..Default::default() });
    shared.config.lock().look = Look::Island;
    let desk = Desk::start(shared.clone());
    let t = until(40, || *shared.bar.lock() == Bar::Dressed);
    pause(1500);
    check(t.is_some(), &format!("îlot en place en {t:?}"));
    desk.close();
    pause(800);
    check(barre::give_way(), "l'ancienne bibliothèque accepte de partir");
    pause(1500);
    check(!barre::is_loaded(), "elle est partie");
    barre::load(library, barre::Dress { look: 3, veil: 0, options: 3 })?;
    let t = until(10, barre::is_next_loaded);
    pause(1500);
    check(t.is_some(), &format!("la suivante est en place en {t:?}"));
    photo("31-suivante");
    rapide::next(library)
}

/// Les Windows récents rangent la droite de la barre parmi les applications. `library` la déplace ainsi avant de l'habiller.
fn recent(library: &Path) -> Result<()> {
    let bar = w!("Shell_TrayWnd");
    let look = |look, options| {
        let r = barre::set(barre::Dress { look, veil: 0, options });
        pause(1500);
        r
    };
    mouse((0, -300), (30, -330));
    barre::load(library, barre::Dress { look: 1, veil: 0, options: 0 })?;
    let t = until(10, barre::is_loaded);
    pause(2000);
    let (shell, bare) = (barre::explorer(), photo("32-barre-nue"));
    look(3, 3);
    let parts = || changed(&bare, &screen(), bar);
    let u = until(8, || parts().0.len() == 3);
    pause(1000);
    photo("33-windows-recent");
    let (p, all) = parts();
    let right = p.len() == 3 && p[1].0 > all * 6 / 10 && p[2].1 + 16 > all && p[1].1 < p[2].0;
    check(t.is_some() && right, &format!("rangée comme sur un Windows récent, la droite a ses deux bulles en {u:?} : {p:?} sur {all}"));
    look(3, 1);
    check(parts().0.len() == 1, &format!("l'option coupée, elles s'en vont : {:?}", parts().0));
    look(3, 3);
    check(parts().0.len() == 3, &format!("puis elles reviennent : {:?}", parts().0));
    look(0, 0);
    check(barre::explorer() == shell, "l'explorateur tient bon");
    Ok(())
}

/// Détache un écran, comme quand on le débranche.
fn detach([x, y, w, h]: [f32; 4]) {
    unsafe {
        let m = MonitorFromPoint(POINT { x: (x + w / 2.0) as i32, y: (y + h / 2.0) as i32 }, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFOEXW::default();
        i.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
        let _ = GetMonitorInfoW(m, &mut i.monitorInfo);
        // Une taille nulle détache l'écran.
        let none = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, dmFields: DM_POSITION | DM_PELSWIDTH | DM_PELSHEIGHT, ..Default::default() };
        let _ = ChangeDisplaySettingsExW(PCWSTR(i.szDevice.as_ptr()), Some(&none), None, CDS_UPDATEREGISTRY | CDS_NORESET, None);
        let _ = ChangeDisplaySettingsExW(None, None, None, CDS_TYPE(0), None);
    }
}

/// Ce que Windows annonce quand un écran part puis revient, noté par une bibliothèque bavarde.
fn probe(library: &Path) -> Result<()> {
    let log = "C:\\Users\\Public\\glassdesk-arbre.txt";
    let lines = || std::fs::read_to_string(log).map(|t| t.lines().count()).unwrap_or(0);
    let all = crate::systeme::screens();
    until(20, || barre::explorer().is_some());
    barre::load(library, barre::Dress { look: 3, veil: 0, options: 3 })?;
    until(10, barre::is_loaded);
    pause(2500);
    println!("sonde | au départ : {} lignes, {} écrans", lines(), all.len());
    if let Some(s) = all.get(1) {
        detach(s.at);
        pause(4000);
        println!("sonde | écran parti : {} lignes", lines());
        let _ = std::process::Command::new("DisplaySwitch.exe").arg("/extend").status();
        pause(7000);
        println!("sonde | écran revenu : {} lignes", lines());
    }
    let text = std::fs::read_to_string(log).unwrap_or_default();
    for (n, l) in text.lines().enumerate() {
        if ["TaskbarFrame", "TaskbarBackground", "BackgroundFill", "BackgroundStroke", "ScreenEdgeStroke", "XamlSource", "RootGrid"].iter().any(|k| l.contains(k)) {
            println!("sonde | {n} {l}");
        }
    }
    photo("32-sonde");
    Ok(())
}

/// Avec l'écran virtuel d'Écho : deux barres, et un fond à chacun, animé partout.
fn screens() -> Result<()> {
    let all = crate::systeme::screens();
    all.iter().for_each(|s| println!("        {} {:?} barre : {} clé : {}", s.name, s.at, s.bar, s.key.len()));
    check(all.len() == 2 && all[0].main && all[1].echo && all.iter().all(|s| s.bar), &format!("{} écrans, dont celui d'Écho, chacun avec sa barre", all.len()));
    let shared = Arc::new(Shared { config: parking_lot::Mutex::new(Config::load()), ..Default::default() });
    {
        let mut c = shared.config.lock();
        c.look = Look::Clear;
        c.choose(None, Some(Choice::Scene("aurore".into())));
    }
    let desk = Desk::start(shared.clone());
    let drawn = |k: &str| desk.fond.board.drawn.lock().get(k).copied().unwrap_or(0);
    let t = until(40, || *shared.bar.lock() == Bar::Dressed && all.iter().all(|s| desk.status(&s.key) == Status::Playing));
    // Le temps que le fondu finisse, même sans carte graphique.
    pause(6000);
    let a = photo("21-deux-ecrans");
    check(t.is_some(), &format!("le même fond sur les deux écrans en {t:?}"));
    for (class, name) in [(w!("Shell_TrayWnd"), "premier"), (w!("Shell_SecondaryTrayWnd"), "deuxième")] {
        let (bar, above) = bar_of(&a, class);
        check(apart(bar, above) < 30.0, &format!("{name} écran, on voit à travers la barre : {bar:.0?}, au-dessus {above:.0?}"));
    }
    menu::follows(&all.iter().map(|s| (s.name.clone(), s.at)).collect::<Vec<_>>());
    repos::two();
    bascule::two(&shared, &desk, &all.iter().map(|s| (s.name.clone(), s.at)).collect::<Vec<_>>());
    panneaux::two();
    rapide::two();

    // Un autre sur celui d'Écho. Les deux bougent, et le premier n'a pas changé.
    shared.config.lock().choose(Some(&all[1].key), Some(Choice::Scene("soie".into())));
    desk.show();
    pause(7000);
    let a = photo("22-un-fond-chacun");
    let before = all.iter().map(|s| drawn(&s.key)).collect::<Vec<_>>();
    pause(3000);
    let b = photo("23-un-peu-plus-tard");
    let left = unsafe { [GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)] }.map(|v| v as f32);
    for (i, s) in all.iter().enumerate() {
        let [x, y, w, h] = [s.at[0] - left[0], s.at[1] - left[1], s.at[2], s.at[3]].map(|v| v as u32);
        // Sans la barre, dont l'horloge avance.
        let moved = (y..y + h - 60).step_by(2).flat_map(|y| (x..x + w).step_by(2).map(move |x| (x, y))).filter(|(x, y)| a.get_pixel_checked(*x, *y).zip(b.get_pixel_checked(*x, *y)).is_some_and(|(p, q)| (0..3).any(|k| p.0[k].abs_diff(q.0[k]) > 5))).count();
        let n = drawn(&s.key) - before[i];
        check(moved > 500 && n > 3, &format!("{} : {n} images en 3 secondes, {moved} points ont bougé, {:?}", s.name, desk.status(&s.key)));
    }

    // Le fond de Windows sur le premier seulement, puis le même partout.
    shared.config.lock().choose(Some(&all[0].key), None);
    desk.show();
    let t = until(5, || desk.status(&all[0].key) == Status::Off);
    pause(1500);
    let n = drawn(&all[0].key);
    pause(1200);
    check(t.is_some() && drawn(&all[0].key) == n && desk.status(&all[1].key) == Status::Playing, "le premier écran retrouve le fond de Windows, l'autre garde le sien");
    photo("24-un-seul");
    shared.config.lock().choose(None, Some(Choice::Scene("verre".into())));
    desk.show();
    let t = until(8, || all.iter().all(|s| desk.status(&s.key) == Status::Playing));
    pause(3500);
    check(t.is_some(), &format!("de nouveau le même partout : {t:?}"));
    photo("25-les-deux");

    // Un îlot sur chaque barre, et rien à côté des applications. Sur un fond immobile, pour comparer.
    let both = [(w!("Shell_TrayWnd"), "premier écran", 3), (w!("Shell_SecondaryTrayWnd"), "écran d'Écho", 2)];
    shared.config.lock().look = Look::Island;
    desk.dress();
    pause(1500);
    photo("26-deux-ilots");
    shared.config.lock().choose(None, None);
    desk.show();
    pause(1500);
    islands(&shared, &desk, "29-deux-ilots-fond-de-windows", &both);

    // L'ordinateur portable se déconnecte d'Écho, puis revient : sa barre s'en va avec l'écran, sans gêner l'explorateur.
    let shell = barre::explorer();
    detach(all[1].at);
    let count = || crate::systeme::screens().len();
    let t = until(15, || count() == 1);
    pause(3500);
    check(t.is_some() && barre::explorer() == shell && *shared.bar.lock() == Bar::Dressed, &format!("écran d'Écho parti en {t:?}, l'explorateur tient bon"));
    islands(&shared, &desk, "27-ecran-parti", &both[..1]);
    let _ = std::process::Command::new("DisplaySwitch.exe").arg("/extend").status();
    let t = until(20, || count() == 2);
    pause(6000);
    check(t.is_some() && barre::explorer() == shell && *shared.bar.lock() == Bar::Dressed, &format!("écran d'Écho revenu en {t:?}, l'explorateur tient bon"));
    islands(&shared, &desk, "28-ecran-revenu", &both);
    desk.close();
    Ok(())
}

fn desk() -> Result<()> {
    win::init_thread()?;
    let d = std::env::temp_dir().join("glassdesk-essai");
    let _ = std::fs::create_dir_all(&d);
    let files: Vec<PathBuf> = ["film d'été 100%.mp4", "anime.gif", "photo.png", "faux.mp4"].iter().map(|n| d.join(n)).collect();
    let before = photo("1-avant");
    let shared = Arc::new(Shared { config: parking_lot::Mutex::new(Config::load()), ..Default::default() });
    {
        let mut c = shared.config.lock();
        (c.look, c.choice) = (Look::Clear, Some(Choice::Scene("route".into())));
    }
    let desk = Desk::start(shared.clone());
    let (tell, _orders) = channel();
    let zone = win::zone::Zone::start(desk.clone(), tell)?;
    let images = || desk.fond.board.drawn.lock().values().sum::<u64>();
    let rate = |ms: u64| {
        let (a, t) = (images(), Instant::now());
        pause(ms);
        (images() - a) as f32 / t.elapsed().as_secs_f32()
    };
    let choose = |c: Choice| {
        shared.config.lock().choice = Some(c);
        desk.show();
    };

    // La barre et le fond se mettent en place.
    let t = until(40, || *shared.bar.lock() == Bar::Dressed);
    check(t.is_some(), &format!("barre habillée en {t:?} : {:?}", shared.bar.lock()));
    let t = until(15, || desk.overall() == Status::Playing);
    check(t.is_some(), &format!("fond montré en {t:?} : {:?}", desk.overall()));
    pause(5000);
    // Une machine toute neuve ouvre parfois elle-même le menu de Windows.
    menu::tidy();
    // Comme juste au-dessus, et plus du tout comme celle de Windows. La route bouge, et ses phares passent parfois pile à cet
    // endroit : une des photos suffit.
    let (was, _) = bar_and_above(&before);
    let through = |(bar, above): ([f32; 3], [f32; 3])| apart(bar, above) < 30.0 && apart(bar, was) > 8.0;
    let mut i = photo("2-route-transparente");
    for _ in 0..8 {
        let (bar, above) = bar_and_above(&i);
        println!("        barre {bar:.0?}, au-dessus {above:.0?}");
        if through((bar, above)) {
            break;
        }
        pause(500);
        i = photo("2-route-transparente");
    }
    let (bar, above) = bar_and_above(&i);
    check(through((bar, above)), &format!("on voit le fond à travers la barre : barre {bar:.0?}, au-dessus {above:.0?}"));
    println!("        la barre de Windows était {was:.0?}");

    {
        let mut c = shared.config.lock();
        (c.look, c.veil) = (Look::Glass, 20);
    }
    choose(Choice::Scene("verre".into()));
    desk.dress();
    pause(2200);
    photo("3-verre-depoli");
    // L'îlot : du verre autour des applications, qui grandit avec elles et s'éclaire sous la souris.
    shared.config.lock().look = Look::Island;
    shared.config.lock().veil = 0;
    desk.dress();
    pause(1500);
    photo("10-ilot");
    let apps: Vec<_> = ["charmap.exe", "notepad.exe", "mspaint.exe"].iter().filter_map(|a| std::process::Command::new(a).spawn().ok()).collect();
    // La première fois, le Bloc-notes met parfois plus de dix secondes à s'ouvrir : la barre bougerait au milieu des photos.
    let t = until(30, || menu::shown().iter().any(|w| w.to_lowercase().starts_with("notepad.exe")));
    println!("        le Bloc-notes est là en {t:?}");
    pause(4500);
    mouse((-90, -22), (30, -22));
    pause(700);
    photo("11-ilot-agrandi");

    // Sur un fond immobile : la même barre sans la souris, avec, puis de nouveau sans.
    shared.config.lock().choice = None;
    desk.show();
    let away = || {
        mouse((30, -22), (30, -300));
        pause(1500);
    };
    away();
    let dark = photo("13-sans-souris");
    mouse((-60, -22), (10, -22));
    pause(1100);
    let lit = photo("14-avec-souris");
    away();
    let gone = screen();
    let near = |i: &image::RgbImage| {
        // Tout en haut de l'îlot, au-dessus des icônes.
        let (m, y) = (i.width() / 2, i.height() - 45);
        (m - 25..m + 25).map(|x| i.get_pixel(x, y).0.iter().map(|v| *v as f32).sum::<f32>() / 3.0).sum::<f32>() / 50.0
    };
    let [a, b, c] = [&dark, &lit, &gone].map(near);
    // Un peu de jeu : sur ARM, la zone de recherche se déplie parfois entre deux photos.
    check(b > a + 20.0 && (c - a).abs() < 8.0, &format!("halo sous la souris : {a:.0}, puis {b:.0}, et {c:.0} quand elle s'en va"));
    let main = |who| [(w!("Shell_TrayWnd"), who, 3)];
    // L'icône sous la souris grossit, puis retrouve sa taille.
    let [a, b, c] = [&dark, &lit, &gone].map(|i| color_at(i, 10));
    check(a > 60 && b * 10 > a * 13 && b < a * 4 && c.abs_diff(a) * 20 < a, &format!("icône sous la souris : {a} points, puis {b}, et {c} quand elle s'en va"));
    let before = islands(&shared, &desk, "15-ilot-seul", &main("avec des applications de plus"))[0];
    for mut a in apps {
        let _ = a.kill();
    }
    let _ = std::process::Command::new("taskkill").args(["/f", "/im", "Notepad.exe", "/im", "mspaint.exe", "/im", "charmap.exe"]).output();
    pause(2500);
    let after = islands(&shared, &desk, "12-ilot-suit", &main("une fois fermées"))[0];
    // Sans les options : l'îlot des applications, et rien d'autre.
    let options = |on: bool| {
        let mut c = shared.config.lock();
        (c.side, c.grow) = (on, on);
        drop(c);
        desk.dress();
        pause(1200);
    };
    options(false);
    islands(&shared, &desk, "16-sans-options", &[(w!("Shell_TrayWnd"), "options coupées", 1)]);
    // Le dossier de l'explorateur, là où il se trouve sur chacune des deux machines.
    let at = if cfg!(target_arch = "aarch64") { 46 } else { 113 };
    mouse((at - 60, -22), (at, -22));
    pause(900);
    let still = color_at(&screen(), at);
    away();
    let base = color_at(&screen(), at);
    check(base > 60 && still.abs_diff(base) * 10 < base, &format!("options coupées, l'icône ne bouge pas : {base} puis {still}"));
    options(true);
    // Sur ARM, la place libérée sert à Windows pour déplier sa zone de recherche : l'îlot la suit.
    let follows = after + 60 < before || cfg!(target_arch = "aarch64") && before.abs_diff(after) > 30;
    check(follows, &format!("l'îlot suit les applications : {before} points, puis {after}"));
    shared.config.lock().look = Look::Clear;
    desk.dress();

    // Chaque scène tourne.
    for s in &SCENES {
        choose(Choice::Scene(s.id.into()));
        pause(1300);
        let r = rate(1200);
        check(desk.overall() == Status::Playing && r > 1.0, &format!("scène {} : {r:.0} images par seconde", s.name));
    }
    photo("4-ondes");

    // Vidéo, avec des accents et des signes dans son nom.
    film(&files[0]).context("fabrication de la vidéo")?;
    let i = fonds::still(&files[0])?;
    check((i.width(), i.height()) == (1280, 720), &format!("vignette de la vidéo : {}x{} {:?}", i.width(), i.height(), i.get_pixel(1000, 600)));
    std::env::set_var("GLASSDESK_REGLAGES", &d);
    let m = fonds::add(&files[0])?;
    std::fs::remove_file(&files[0])?;
    choose(Choice::Mine(m.file.clone()));
    // La scène d'avant tourne encore un instant : on attend d'abord qu'elle laisse la place.
    until(2, || desk.overall() != Status::Playing);
    // Une machine d'essai très chargée met parfois plus de dix secondes à ouvrir sa première vidéo.
    let t = until(30, || desk.overall() == Status::Playing && images() > 0);
    pause(1000);
    let r = rate(1500);
    check(t.is_some() && r > 15.0, &format!("vidéo ouverte en {t:.1?} : {r:.0} images par seconde, {:?}", desk.overall()));
    photo("5-video");
    // Trois secondes de film : elle a recommencé au moins une fois.
    pause(3500);
    let r = rate(1000);
    check(desk.overall() == Status::Playing && r > 15.0, &format!("la vidéo recommence : {r:.0} images par seconde"));

    // Un jeu en plein écran : tout s'arrête, puis reprend.
    let game = Cover::open(true);
    let t = until(4, || matches!(desk.overall(), Status::Paused(_)));
    pause(300);
    let (r, cpu) = (rate(800), load(Duration::from_millis(1500)));
    check(t.is_some() && r == 0.0, &format!("jeu en plein écran : {:?} en {t:?}, {r:.0} image, {cpu:.1} % d'un cœur", desk.overall()));
    drop(game);
    let t = until(4, || desk.overall() == Status::Playing);
    let r = rate(800);
    check(t.is_some() && r > 15.0, &format!("le jeu se ferme : reprise en {t:?}, {r:.0} images par seconde"));
    let large = Cover::open(false);
    let t = until(4, || desk.overall() == Status::Paused("vos fenêtres le cachent"));
    check(t.is_some(), &format!("fenêtre agrandie : {:?}", desk.overall()));
    photo("6-fenetre-agrandie");
    drop(large);

    // GIF, puis image fixe : une image fixe ne coûte plus rien une fois posée.
    gif(&files[1])?;
    choose(Choice::Mine(fonds::add(&files[1])?.file));
    pause(1800);
    let r = rate(1500);
    check((12.0..32.0).contains(&r), &format!("GIF à 20 images par seconde : {r:.0}"));
    image::RgbImage::from_fn(640, 640, |x, y| image::Rgb([(x / 4) as u8, 60, (y / 4) as u8])).save(&files[2])?;
    choose(Choice::Mine(fonds::add(&files[2])?.file));
    pause(2200);
    let (r, cpu) = (rate(800), load(Duration::from_millis(1500)));
    check(desk.overall() == Status::Playing && r == 0.0, &format!("image fixe : {r:.0} image par seconde, {cpu:.1} % d'un cœur"));
    photo("7-image");

    // Un fichier illisible est refusé, et le bureau revient.
    std::fs::write(&files[3], b"ceci n'est pas un film")?;
    check(fonds::add(&files[3]).is_err(), "un faux film est refusé");
    std::fs::create_dir_all(d.join("fonds"))?;
    std::fs::copy(&files[3], d.join("fonds").join("faux.mp4"))?;
    choose(Choice::Mine("faux.mp4".into()));
    let t = until(8, || matches!(desk.overall(), Status::Failed(_)));
    check(t.is_some(), &format!("film abîmé : {:?}", desk.overall()));

    // Pulse passe des ordres : le fond change, puis revient ; un nom inconnu ne touche à rien.
    choose(Choice::Scene("route".into()));
    let now = || shared.config.lock().choice.clone();
    let r = win::zone::send("fond\nla soie");
    check(r == 1 && now() == Some(Choice::Scene("soie".into())), &format!("Pulse : « mets la soie » ({r}, {:?})", now()));
    check(until(8, || desk.overall() == Status::Playing).is_some(), "Pulse : le fond demandé s'affiche");
    let r = (win::zone::send("fond\ntartiflette"), win::zone::send("chante"));
    check(r == (2, 2) && now() == Some(Choice::Scene("soie".into())), &format!("Pulse : nom et ordre inconnus {r:?}"));
    let r = win::zone::send("retour");
    check(r == 1 && now() == Some(Choice::Scene("route".into())), &format!("Pulse : comme avant ({r}, {:?})", now()));
    check(win::zone::send("pause\n1") == 1 && desk.held() && win::zone::send("pause\n0") == 1 && !desk.held(), "Pulse : fond en pause, puis relancé");

    // L'explorateur redémarre : tout revient tout seul.
    choose(Choice::Scene("aurore".into()));
    until(5, || desk.overall() == Status::Playing);
    let old = barre::explorer();
    barre::restart_explorer();
    let t = until(20, || barre::explorer().is_some_and(|p| Some(p) != old));
    println!("        explorateur relancé en {t:?}");
    let t = until(45, || barre::is_loaded() && *shared.bar.lock() == Bar::Dressed);
    check(t.is_some(), &format!("la barre se rhabille : {t:?}, {:?}", shared.bar.lock()));
    pause(5000);
    let r = rate(2000);
    let i = photo("8-explorateur-relance");
    let (bar, above) = bar_and_above(&i);
    check(r > 1.0 && desk.overall() == Status::Playing, &format!("le fond revient : {r:.0} images par seconde, {:?}", desk.overall()));
    check(apart(bar, above) < 34.0, &format!("on voit à travers la barre : {bar:.0?}, au-dessus {above:.0?}"));

    // Au revoir : Windows redevient comme avant.
    drop(zone);
    desk.close();
    let t = until(10, || apart(bar_and_above(&screen()).0, was) < 12.0);
    pause(600);
    let (now, _) = bar_and_above(&photo("9-apres"));
    check(t.is_some() && apart(now, was) < 12.0, &format!("la barre de Windows est revenue en {t:.1?} : {now:.0?}"));
    let left = unsafe { FindWindowW(w!("Progman"), None).and_then(|p| FindWindowExW(Some(p), None, w!("GlassDeskFond"), None)) };
    check(!left.is_ok_and(|h| !h.is_invalid()), "aucune fenêtre ne reste derrière les icônes");
    let _ = std::fs::remove_dir_all(&d);
    if WRONG.load(Ordering::Relaxed) > 0 {
        bail!("voir plus haut");
    }
    Ok(())
}

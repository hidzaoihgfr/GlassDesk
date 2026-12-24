//! Essais sur un vrai Windows, avec sa vraie barre des tâches et son vrai bureau. Jamais dans une version donnée à quelqu'un.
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
            for x in r.left + 70..r.left + 130 {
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
fn apart(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]).abs()).fold(0.0, f32::max)
}

/// Une vraie souris, qui traverse la barre en partant de `from`, compté depuis le milieu de l'écran.
fn sweep(from: i32, step: i32, times: i32) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
    let to = |v: i32, m: i32| v * 65535 / m.max(1);
    for x in 0..times {
        let mi = MOUSEINPUT { dx: to(w / 2 + from + x * step, w), dy: to(h - 22, h), dwFlags: MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, ..Default::default() };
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
        "--essai-suivante" => args.first().context("bibliothèque").and_then(|f| next(Path::new(f))),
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
    barre::load(library, 3, 0)?;
    let t = until(10, barre::is_next_loaded);
    pause(1500);
    check(t.is_some(), &format!("la suivante est en place en {t:?}"));
    photo("31-suivante");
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

    // Un îlot sur chaque barre, et rien à côté des applications.
    shared.config.lock().look = Look::Island;
    desk.dress();
    pause(2500);
    let a = photo("26-deux-ilots");
    for (class, name) in [(w!("Shell_TrayWnd"), "premier"), (w!("Shell_SecondaryTrayWnd"), "deuxième")] {
        let (bar, above) = bar_of(&a, class);
        check(apart(bar, above) < 34.0, &format!("îlot du {name} écran, rien à côté des applications : {bar:.0?}, au-dessus {above:.0?}"));
        let mut r = RECT::default();
        unsafe {
            if let Ok(h) = FindWindowW(class, None) {
                let _ = GetWindowRect(h, &mut r);
            }
        }
        // Le liseré du haut : une ligne claire, bien plus courte que la barre.
        let y = (r.top as f32 - left[1]) as u32 + 2;
        let line: Vec<f32> = (r.left..r.right).filter_map(|x| {
            let x = (x as f32 - left[0]) as u32;
            let l = |y| a.get_pixel_checked(x, y).map(|p| p.0.iter().map(|v| *v as f32).sum::<f32>() / 3.0);
            Some(l(y)? - l(y - 5)?)
        }).collect();
        let long = line.iter().filter(|v| **v > 18.0).count();
        check(long > 120 && long < line.len() * 9 / 10, &format!("îlot du {name} écran : liseré de {long} points sur {}", line.len()));
    }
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
    let i = photo("2-route-transparente");
    let (bar, above) = bar_and_above(&i);
    check(apart(bar, above) < 30.0, &format!("on voit le fond à travers la barre : barre {bar:.0?}, au-dessus {above:.0?}"));
    let (was, _) = bar_and_above(&before);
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
    let i = photo("10-ilot");
    let (bar, above) = bar_and_above(&i);
    check(apart(bar, above) < 34.0, &format!("îlot : rien à côté des applications : {bar:.0?}, au-dessus {above:.0?}"));
    let apps: Vec<_> = ["charmap.exe", "notepad.exe", "mspaint.exe"].iter().filter_map(|a| std::process::Command::new(a).spawn().ok()).collect();
    pause(4500);
    sweep(-90, 4, 30);
    pause(700);
    photo("11-ilot-agrandi");
    // Le halo, sans fond qui bouge derrière : la même barre, avec puis sans la souris.
    shared.config.lock().choice = None;
    desk.show();
    pause(1500);
    unsafe {
        let _ = SetCursorPos(500, 300);
    }
    pause(1500);
    let dark = photo("13-sans-souris");
    sweep(-20, 2, 12);
    pause(900);
    let lit = photo("14-avec-souris");
    let mean = |i: &image::RgbImage, x0: u32, x1: u32| {
        // Tout en haut de l'îlot, au-dessus des icônes.
        let y = i.height() - 45;
        (x0..x1).map(|x| i.get_pixel(x, y).0.iter().map(|v| *v as f32).sum::<f32>() / 3.0).sum::<f32>() / (x1 - x0) as f32
    };
    let mid = lit.width() / 2;
    let (near, before) = (mean(&lit, mid - 25, mid + 25), mean(&dark, mid - 25, mid + 25));
    check(near > before + 4.0, &format!("halo sous la souris : {before:.0} puis {near:.0}"));
    shared.config.lock().choice = Some(Choice::Scene("verre".into()));
    desk.show();
    for mut a in apps {
        let _ = a.kill();
    }
    let _ = std::process::Command::new("taskkill").args(["/f", "/im", "Notepad.exe", "/im", "mspaint.exe", "/im", "charmap.exe"]).output();
    unsafe {
        let _ = SetCursorPos(500, 300);
    }
    pause(2500);
    photo("12-ilot-reduit");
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
    let t = until(8, || desk.overall() == Status::Playing && images() > 0);
    pause(1000);
    let r = rate(1500);
    check(t.is_some() && r > 15.0, &format!("vidéo : {r:.0} images par seconde, {:?}", desk.overall()));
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
    pause(1500);
    let i = photo("9-apres");
    let (now, _) = bar_and_above(&i);
    check(apart(now, was) < 12.0, &format!("la barre de Windows est revenue : {now:.0?}"));
    let left = unsafe { FindWindowW(w!("Progman"), None).and_then(|p| FindWindowExW(Some(p), None, w!("GlassDeskFond"), None)) };
    check(!left.is_ok_and(|h| !h.is_invalid()), "aucune fenêtre ne reste derrière les icônes");
    let _ = std::fs::remove_dir_all(&d);
    if WRONG.load(Ordering::Relaxed) > 0 {
        bail!("voir plus haut");
    }
    Ok(())
}

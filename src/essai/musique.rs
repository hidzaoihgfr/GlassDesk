//! L'îlot de la musique : un faux lecteur, puis de vrais gestes dans la barre des tâches.
use super::*;
use parking_lot::Mutex;
use windows::core::HSTRING;
use windows::Foundation::{TimeSpan, TypedEventHandler};
use windows::Media::*;
use windows::Storage::Streams::{DataWriter, InMemoryRandomAccessStream, RandomAccessStreamReference};
use windows::Win32::System::WinRT::ISystemMediaTransportControlsInterop;
use windows::Win32::UI::Input::KeyboardAndMouse::*;

/// La couleur de la fausse pochette.
const INK: [u8; 3] = [226, 104, 32];

/// Un lecteur : sa fenêtre, ce que Windows sait de lui, et ce qu'on lui a demandé.
pub struct Fake {
    window: isize,
    media: SystemMediaTransportControls,
    asked: Arc<Mutex<Vec<String>>>,
}

fn time(s: f64) -> TimeSpan {
    TimeSpan { Duration: (s * 1e7) as i64 }
}

impl Fake {
    pub fn new() -> Result<Fake> {
        let (ok, made) = channel();
        std::thread::spawn(move || unsafe {
            unsafe extern "system" fn on(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
                DefWindowProcW(h, m, w, l)
            }
            let open = || -> windows::core::Result<HWND> {
                let me = GetModuleHandleW(None)?;
                let c = WNDCLASSW { lpfnWndProc: Some(on), hInstance: me.into(), lpszClassName: w!("GlassDeskFaux"), hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), ..Default::default() };
                RegisterClassW(&c);
                CreateWindowExW(WINDOW_EX_STYLE(0), w!("GlassDeskFaux"), w!("Lecteur d'essai"), WS_OVERLAPPEDWINDOW | WS_VISIBLE | WS_MINIMIZE, 200, 200, 500, 300, None, None, Some(me.into()), None)
            };
            let _ = ok.send(open().map(|h| h.0 as isize));
            let mut m = MSG::default();
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
        });
        let window = made.recv()??;
        let from = windows::core::factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
        let media: SystemMediaTransportControls = unsafe { from.GetForWindow(HWND(window as *mut _))? };
        let asked: Arc<Mutex<Vec<String>>> = Arc::default();
        let (a, b) = (asked.clone(), asked.clone());
        media.ButtonPressed(&TypedEventHandler::new(move |me: windows::core::Ref<SystemMediaTransportControls>, e: windows::core::Ref<SystemMediaTransportControlsButtonPressedEventArgs>| {
            let (Some(me), Some(e)) = (me.as_ref(), e.as_ref()) else { return Ok(()) };
            let what = match e.Button()? {
                SystemMediaTransportControlsButton::Play => {
                    me.SetPlaybackStatus(MediaPlaybackStatus::Playing)?;
                    "lecture"
                }
                SystemMediaTransportControlsButton::Pause => {
                    me.SetPlaybackStatus(MediaPlaybackStatus::Paused)?;
                    "pause"
                }
                SystemMediaTransportControlsButton::Next => "suivant",
                SystemMediaTransportControlsButton::Previous => "précédent",
                _ => "autre chose",
            };
            a.lock().push(what.into());
            Ok(())
        }))?;
        media.PlaybackPositionChangeRequested(&TypedEventHandler::new(move |_, e: windows::core::Ref<PlaybackPositionChangeRequestedEventArgs>| {
            if let Some(e) = e.as_ref() {
                b.lock().push(format!("aller à {}", e.RequestedPlaybackPosition()?.Duration / 10_000_000));
            }
            Ok(())
        }))?;
        media.SetIsEnabled(true)?;
        media.SetIsPlayEnabled(true)?;
        media.SetIsPauseEnabled(true)?;
        media.SetIsNextEnabled(true)?;
        media.SetIsPreviousEnabled(true)?;
        Ok(Fake { window, media, asked })
    }

    pub fn play(&self, title: &str, artist: &str, ink: [u8; 3]) -> Result<()> {
        // Une pochette unie, avec un bord blanc que la bulle doit garder.
        let mut png = std::io::Cursor::new(vec![]);
        image::RgbImage::from_pixel(300, 300, image::Rgb(ink)).write_to(&mut png, image::ImageFormat::Png)?;
        let to = InMemoryRandomAccessStream::new()?;
        let w = DataWriter::CreateDataWriter(&to.GetOutputStreamAt(0)?)?;
        w.WriteBytes(png.get_ref())?;
        w.StoreAsync()?.join()?;
        w.FlushAsync()?.join()?;
        let d = self.media.DisplayUpdater()?;
        d.SetType(MediaPlaybackType::Music)?;
        d.MusicProperties()?.SetTitle(&HSTRING::from(title))?;
        d.MusicProperties()?.SetArtist(&HSTRING::from(artist))?;
        d.SetThumbnail(&RandomAccessStreamReference::CreateFromStream(&to)?)?;
        d.Update()?;
        self.media.SetPlaybackStatus(MediaPlaybackStatus::Playing)?;
        Ok(())
    }
    /// Se met à jouer aussitôt, sans rien préparer d'autre.
    pub fn begin(&self, title: &str) -> Result<()> {
        let d = self.media.DisplayUpdater()?;
        d.SetType(MediaPlaybackType::Music)?;
        d.MusicProperties()?.SetTitle(&HSTRING::from(title))?;
        d.Update()?;
        Ok(self.media.SetPlaybackStatus(MediaPlaybackStatus::Playing)?)
    }
    /// Ce lecteur s'en va.
    pub fn quit(self) {
        let _ = self.media.SetIsEnabled(false);
        let _ = unsafe { PostMessageW(Some(HWND(self.window as *mut _)), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
    fn radio(&self, title: &str) -> Result<()> {
        let d = self.media.DisplayUpdater()?;
        d.ClearAll()?;
        d.SetType(MediaPlaybackType::Music)?;
        d.MusicProperties()?.SetTitle(&HSTRING::from(title))?;
        d.Update()?;
        self.be_at(0.0, 0.0)
    }
    fn be_at(&self, at: f64, long: f64) -> Result<()> {
        let t = SystemMediaTransportControlsTimelineProperties::new()?;
        t.SetStartTime(time(0.0))?;
        t.SetMinSeekTime(time(0.0))?;
        t.SetPosition(time(at))?;
        t.SetMaxSeekTime(time(long))?;
        t.SetEndTime(time(long))?;
        Ok(self.media.UpdateTimelineProperties(&t)?)
    }
    /// Les lecteurs que Windows connaît en ce moment, et ce qu'il en sait : nom, titre, joue-t-il, et sa pochette.
    pub fn known() -> Vec<(String, String, bool, bool)> {
        use windows::Media::Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status};
        let one = |s: Session| {
            let p = s.TryGetMediaPropertiesAsync().and_then(|p| p.join());
            let title = p.as_ref().map(|p| p.Title().map(|t| t.to_string()).unwrap_or_default()).unwrap_or_else(|e| format!("erreur {e}"));
            let playing = s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()) == Ok(Status::Playing);
            (s.SourceAppUserModelId().map(|i| i.to_string()).unwrap_or_default(), title, playing, p.and_then(|p| p.Thumbnail()).is_ok())
        };
        let list = || -> windows::core::Result<Vec<_>> { Ok(Manager::RequestAsync()?.join()?.GetSessions()?.into_iter().map(one).collect()) };
        list().unwrap_or_else(|e| vec![(format!("erreur {e}"), String::new(), false, false)])
    }
    /// A-t-on reçu cette demande ?
    pub fn got(&self, what: &str) -> bool {
        let t = until(4, || self.asked.lock().iter().any(|a| a.starts_with(what)));
        let all = std::mem::take(&mut *self.asked.lock());
        check(t.is_some() && all.len() == 1, &format!("le lecteur a reçu « {what} » en {t:?} : {all:?}"));
        t.is_some()
    }
}

/// Temps de processeur déjà utilisé par un programme, en secondes.
pub(super) fn busy(pid: u32) -> f32 {
    use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    let mut t = [FILETIME::default(); 4];
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return 0.0 };
        let [a, b, c, d] = &mut t;
        let _ = GetProcessTimes(p, a, b, c, d);
        let _ = CloseHandle(p);
    }
    [t[2], t[3]].iter().map(|f| (((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7) as f32).sum()
}

/// Les fils d'un programme : ce qu'ils ont déjà utilisé, en secondes, leur nom et les fenêtres qu'ils tiennent.
fn threads(pid: u32) -> Vec<(u32, f32, String)> {
    use windows::Win32::System::Diagnostics::ToolHelp::{CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32};
    use windows::Win32::System::Threading::{GetThreadDescription, GetThreadTimes, OpenThread, THREAD_QUERY_LIMITED_INFORMATION};
    unsafe extern "system" fn one(h: HWND, to: LPARAM) -> windows::core::BOOL {
        let mut b = [0u16; 64];
        let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
        let to = unsafe { &mut *(to.0 as *mut Vec<String>) };
        to.push(String::from_utf16_lossy(&b[..n]));
        true.into()
    }
    let mut all = vec![];
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return all };
        let mut e = THREADENTRY32 { dwSize: std::mem::size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(s, &mut e).is_ok();
        while more {
            if e.th32OwnerProcessID == pid {
                if let Ok(t) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, e.th32ThreadID) {
                    let mut f = [FILETIME::default(); 4];
                    let [a, b, c, d] = &mut f;
                    let _ = GetThreadTimes(t, a, b, c, d);
                    let name = GetThreadDescription(t).ok().and_then(|p| p.to_string().ok()).unwrap_or_default();
                    let mut held: Vec<String> = vec![];
                    let _ = EnumThreadWindows(e.th32ThreadID, Some(one), LPARAM(&mut held as *mut _ as isize));
                    held.dedup();
                    held.truncate(6);
                    let _ = CloseHandle(t);
                    all.push((e.th32ThreadID, [f[2], f[3]].iter().map(|f| (((f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64) as f64 / 1e7) as f32).sum(), format!("« {name} » {}", held.join(" "))));
                }
            }
            more = Thread32Next(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    all
}
/// Les fils de l'explorateur où nous vivons : tout ce que nous faisons chez lui s'y passe.
fn home() -> Vec<u32> {
    let mut all: Vec<u32> = barre::rooms().into_iter().map(|h| unsafe { GetWindowThreadProcessId(HWND(h as *mut _), None) }).collect();
    all.sort();
    all.dedup();
    all
}
/// Qui travaille dans ce programme, pendant ce temps-là ? Nos fils portent la marque « ici ».
fn workers(pid: u32, ms: u64) {
    let home = home();
    let before = threads(pid);
    pause(ms);
    let mut all: Vec<(f32, u32, String)> = threads(pid).into_iter().map(|(id, t, n)| ((t - before.iter().find(|b| b.0 == id).map_or(0.0, |b| b.1)) * 100_000.0 / ms as f32, id, n)).collect();
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (load, id, name) in all.iter().filter(|a| a.0 > 0.2 || home.contains(&a.1)) {
        println!("        fil {id}{} : {load:.1} % {name}", if home.contains(id) { " (ici)" } else { "" });
    }
}

fn button(flags: MOUSE_EVENT_FLAGS, data: i32) {
    let mi = MOUSEINPUT { dwFlags: flags, mouseData: data as u32, ..Default::default() };
    unsafe { SendInput(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi } }], std::mem::size_of::<INPUT>() as i32) };
}
/// Va à cet endroit de l'écran, compté depuis son coin en bas à gauche, et clique.
fn click(x: i32, up: i32) {
    go(x, up);
    button(MOUSEEVENTF_LEFTDOWN, 0);
    pause(70);
    button(MOUSEEVENTF_LEFTUP, 0);
}
fn go(x: i32, up: i32) {
    let half = unsafe { GetSystemMetrics(SM_CXSCREEN) } / 2;
    mouse((x - half + 14, -up - 3), (x - half, -up));
    pause(250);
}
fn away() {
    mouse((0, -300), (30, -330));
    pause(700);
}

/// Ce qu'on lit dans la bulle : ses bords, les milieux de ses trois boutons, et l'avancée de sa ligne.
#[derive(Debug, Default)]
struct Seen {
    parts: Vec<(usize, usize)>,
    buttons: Vec<i32>,
    playing: bool,
    line: f32,
    ink: [u8; 3],
}
impl Seen {
    /// `bare` : la même barre, transparente.
    fn read(bare: &image::RgbImage, i: &image::RgbImage) -> Seen {
        let (parts, _) = changed(bare, i, w!("Shell_TrayWnd"));
        let (from, to) = parts.first().copied().unwrap_or_default();
        let top = i.height() as i32 - 46;
        let light = |x: usize, y: i32| i.get_pixel_checked(x as u32, y as u32).is_some_and(|p| p.0.iter().all(|v| *v > 200));
        // Les seuls traits clairs aussi hauts : ceux des boutons, le premier pour reculer, le dernier pour avancer.
        let mut bars: Vec<(usize, usize)> = vec![];
        for x in (from + 40..to).filter(|x| (top + 15..top + 25).all(|y| light(*x, y))) {
            match bars.last_mut() {
                Some(b) if b.1 == x => b.1 = x + 1,
                _ => bars.push((x, x + 1)),
            }
        }
        let at = |b: Option<&(usize, usize)>, more: i32| b.map(|b| b.0 as i32 + more).unwrap_or(-1);
        // Un bouton sur trente points : le recul commence à 7, l'avance finit à 21.
        let buttons = if bars.len() >= 2 { vec![at(bars.first(), 7), (at(bars.first(), 7) + at(bars.last(), -5)) / 2, at(bars.last(), -5)] } else { vec![] };
        // La pause a deux larges barres ; la lecture n'a que le bord de son triangle.
        let playing = buttons.get(1).is_some_and(|m| bars.iter().filter(|b| b.1 - b.0 >= 3 && (b.0 as i32 - m).abs() < 10).count() == 2);
        let y = top + 40;
        // Un peu plus pâle quand elle montre le volume.
        let done = (from + 13..to.saturating_sub(13)).filter(|x| i.get_pixel_checked(*x as u32, y as u32).is_some_and(|p| p.0.iter().all(|v| *v > 150))).count();
        let line = done as f32 / (to.saturating_sub(from + 26)).max(1) as f32;
        Seen { ink: i.get_pixel_checked(from as u32 + 22, top as u32 + 20).map(|p| p.0).unwrap_or_default(), parts, buttons, playing, line }
    }
}

/// Ce que remplit la ligne d'avancée, en points et fractions de point, lu très vite sur l'écran.
fn filled(from: i32, to: i32) -> f32 {
    unsafe {
        let (w, y) = (to - from, GetSystemMetrics(SM_CYSCREEN) - 6);
        let dc = GetDC(None);
        let mem = CreateCompatibleDC(Some(dc));
        let bmp = CreateCompatibleBitmap(dc, w, 1);
        let old = SelectObject(mem, bmp.into());
        let _ = BitBlt(mem, 0, 0, w, 1, Some(dc), from, y, SRCCOPY | CAPTUREBLT);
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: w, biHeight: -1, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * 4) as usize];
        GetDIBits(mem, bmp, 0, 1, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, dc);
        // Le blanc de la partie remplie, au-dessus du gris du reste.
        px.chunks_exact(4).map(|p| ((p[1] as f32 - 110.0) / 75.0).clamp(0.0, 1.0)).sum()
    }
}
/// Suit la ligne pendant ce temps-là.
fn follow(from: i32, to: i32, ms: u64) -> Vec<f32> {
    let t = Instant::now();
    let mut v = vec![];
    while t.elapsed() < Duration::from_millis(ms) {
        v.push(filled(from, to));
        pause(12);
    }
    v
}
/// La suit jusque-là. Une machine d'essai très chargée la laisse parfois partir en retard.
fn glide(on: (i32, i32), from: f32, to: f32, ms: u64) -> (bool, usize) {
    let mut v = follow(on.0, on.1, ms);
    let t = Instant::now();
    while v.last().is_none_or(|x| (x - to).abs() >= 4.0) && t.elapsed() < Duration::from_secs(3) {
        v.extend(follow(on.0, on.1, 50));
    }
    slid(&v, from, to)
}
/// A-t-elle glissé d'un bout à l'autre, sans sauter ? Renvoie aussi le nombre de places vues en chemin.
fn slid(v: &[f32], from: f32, to: f32) -> (bool, usize) {
    let (low, high) = (from.min(to) + 3.0, from.max(to) - 3.0);
    let mut on = v.iter().filter(|x| (low..high).contains(*x)).map(|x| x.round() as i32).collect::<Vec<_>>();
    on.dedup();
    let end = v.last().copied().unwrap_or_default();
    (on.len() >= 4 && (end - to).abs() < 4.0, on.len())
}

/// Photo de la barre, une fois la souris partie.
fn look(bare: &image::RgbImage, name: &str) -> Seen {
    away();
    let s = Seen::read(bare, &photo(name));
    println!("        {name} : {s:?}");
    s
}
fn near(a: [u8; 3], b: [u8; 3]) -> bool {
    (0..3).all(|k| a[k].abs_diff(b[k]) < 16)
}

pub fn size(w: u32, h: u32) {
    let m = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, dmPelsWidth: w, dmPelsHeight: h, dmFields: DM_PELSWIDTH | DM_PELSHEIGHT, ..Default::default() };
    println!("        écran en {w} sur {h} : {}", unsafe { ChangeDisplaySettingsW(Some(&m), CDS_TYPE(0)) }.0);
    pause(4000);
}

pub fn run() -> Result<()> {
    // Un écran de la taille habituelle : tout doit y tenir.
    size(1920, 1080);
    let wide = unsafe { GetSystemMetrics(SM_CXSCREEN) } as usize;
    let fake = Fake::new()?;
    let shared = Arc::new(Shared { config: parking_lot::Mutex::new(Config::load()), ..Default::default() });
    (shared.config.lock().look, shared.config.lock().choice) = (Look::Clear, None);
    away();
    photo("40-avant");
    let desk = Desk::start(shared.clone());
    let t = until(20, || *shared.bar.lock() == Bar::Dressed);
    pause(1500);
    away();
    let bare = screen();
    let shell = barre::explorer();
    shared.config.lock().look = Look::Island;
    desk.dress();
    pause(1500);
    let s = look(&bare, "41-sans-musique");
    check(t.is_some() && s.parts.len() == 3, "rien ne joue : pas de bulle à gauche");

    // Un morceau commence.
    fake.be_at(107.0, 258.0)?;
    fake.play("Nightcall", "Kavinsky", INK)?;
    let all = windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?.GetSessions()?;
    println!("        lecteurs vus par Windows : {:?}", all.into_iter().map(|s| s.SourceAppUserModelId().map(|i| i.to_string())).collect::<Vec<_>>());
    let t = until(6, || changed(&bare, &screen(), w!("Shell_TrayWnd")).0.len() == 4);
    pause(900);
    let s = look(&bare, "42-musique");
    check(t.is_some() && s.parts.len() == 4 && s.parts[0].1 + 6 < s.parts[1].0, &format!("la musique apparaît à gauche en {t:?} : {:?} sur {wide}", s.parts));
    check(near(s.ink, INK), &format!("la pochette est la bonne : {:?}", s.ink));
    check(s.playing && s.buttons.len() == 3, &format!("ses boutons : {:?}", s.buttons));
    check((0.40..0.50).contains(&s.line), &format!("l'avancée : {:.2} pour 107 secondes sur 258", s.line));
    if s.buttons.len() != 3 {
        bail!("sans boutons, le reste ne peut pas s'essayer");
    }
    let (left, right, at) = (s.parts[0].0 as i32, s.parts[0].1 as i32, s.buttons.clone());

    // De vrais clics.
    click(at[2], 26);
    fake.got("suivant");
    click(at[0], 26);
    fake.got("précédent");
    click(at[1], 26);
    fake.got("pause");
    let s = look(&bare, "43-en-pause");
    check(s.parts.len() == 4 && !s.playing, "en pause, la bulle reste et montre la lecture");
    click(at[1], 26);
    fake.got("lecture");
    let s = look(&bare, "44-reprise");
    check(s.playing, "de nouveau en lecture");
    click(left + 13 + (right - left - 26) * 3 / 4, 6);
    fake.got("aller à 19");
    fake.be_at(193.5, 258.0)?;
    pause(700);
    let s = look(&bare, "45-plus-loin");
    check((0.74..0.82).contains(&s.line), &format!("l'avancée suit : {:.2}", s.line));

    // Rien ne saute : ni le volume, ni l'avancée, ni un saut dans le morceau.
    let (a, b) = (left + 9, right - 9);
    let full = (b - a) as f32;
    // Une machine d'essai très chargée saute parfois des images : trois essais, pas plus.
    let (mut steps, mut most) = (0, 0.0);
    for _ in 0..3 {
        let v = follow(a, b, 2600).windows(2).map(|w| w[1] - w[0]).filter(|d| d.abs() > 0.004).collect::<Vec<_>>();
        (steps, most) = (v.len(), v.into_iter().fold(0.0, f32::max));
        if steps >= 6 && most < 0.7 {
            break;
        }
    }
    check(steps >= 6 && most < 0.7, &format!("l'avancée glisse : {steps} petits pas en 2,6 secondes, le plus grand de {most:.2} point"));
    let thrice = |go: &dyn Fn() -> (bool, usize)| {
        let mut r = (false, 0);
        for _ in 0..3 {
            r = go();
            if r.0 {
                break;
            }
            pause(2200);
        }
        r
    };
    let (ok, n) = thrice(&|| {
        let start = filled(a, b);
        barre::show_volume(20);
        glide((a, b), start, full * 0.2, 700)
    });
    check(ok, &format!("la ligne va de l'avancée au volume en passant par {n} places"));
    let (ok, n) = thrice(&|| {
        barre::show_volume(20);
        pause(600);
        barre::show_volume(85);
        glide((a, b), full * 0.2, full * 0.85, 700)
    });
    check(ok, &format!("le volume monte de 20 à 85 % en passant par {n} places"));
    let (ok, n) = thrice(&|| {
        pause(1700);
        let _ = fake.be_at(193.5, 258.0);
        pause(1200);
        let now = filled(a, b);
        let _ = fake.be_at(30.0, 258.0);
        glide((a, b), now, full * 31.0 / 258.0, 1100)
    });
    check(ok, &format!("un retour en arrière dans le morceau passe par {n} places"));
    fake.be_at(193.5, 258.0)?;
    pause(1200);

    // La molette, puis la pochette, qui montre le lecteur.
    go(at[1], 26);
    photo("46-sous-la-souris");
    button(MOUSEEVENTF_WHEEL, -240);
    pause(500);
    let turned = win::musique::TURNED.load(Ordering::Relaxed);
    check(barre::explorer() == shell && turned == -240, &format!("la molette arrive jusqu'à GlassDesk : {turned}"));
    // Ces machines n'ont pas de son : le volume est annoncé à la main.
    away();
    barre::show_volume(30);
    pause(400);
    let s = Seen::read(&bare, &photo("47-volume"));
    check((0.27..0.35).contains(&s.line), &format!("le volume à 30 % : la ligne en montre {:.2}", s.line));
    pause(1500);
    let s = look(&bare, "56-volume-passe");
    check(s.line > 0.74, &format!("puis l'avancée revient : {:.2}", s.line));
    let front = || unsafe { GetForegroundWindow().0 as isize == fake.window && !IsIconic(HWND(fake.window as *mut _)).as_bool() };
    check(!front(), "le lecteur est réduit");
    click(left + 20, 26);
    let t = until(4, front);
    if t.is_none() {
        let mut name = [0u16; 128];
        let h = unsafe { GetForegroundWindow() };
        let n = unsafe { GetClassNameW(h, &mut name) } as usize;
        println!("        devant : {} ; lecteur réduit : {}", String::from_utf16_lossy(&name[..n]), unsafe { IsIconic(HWND(fake.window as *mut _)) }.as_bool());
        photo("53-lecteur");
    }
    check(t.is_some(), &format!("un clic sur la pochette le montre en {t:?}"));
    unsafe {
        let _ = ShowWindow(HWND(fake.window as *mut _), SW_MINIMIZE);
    }

    // Un autre morceau, au titre trop long, puis plus rien.
    fake.play("Une chanson dont le titre ne tient pas dans la barre", "Un groupe avec un nom assez long lui aussi", [40, 90, 210])?;
    fake.be_at(2.0, 3723.0)?;
    pause(1500);
    let s = look(&bare, "48-autre-morceau");
    check(s.parts.len() == 4 && near(s.ink, [40, 90, 210]) && s.line < 0.03, &format!("le morceau suivant : {:?}, pochette {:?}, avancée {:.2}", s.parts, s.ink, s.line));
    // Ce que cela demande au PC, la musique affichée et la souris ailleurs.
    // Le plus calme de quatre moments est celui qui parle de nous. L'explorateur a aussi son propre travail, surtout juste après son
    // démarrage : c'est le fil de la barre, où nous vivons, qui compte.
    let calm = || {
        let used = || {
            let (home, pid) = (home(), barre::explorer().unwrap_or_default());
            [busy(std::process::id()), busy(pid), threads(pid).iter().filter(|t| home.contains(&t.0)).map(|t| t.1).sum()]
        };
        let mut least = [f32::MAX; 3];
        for _ in 0..4 {
            let (before, t) = (used(), Instant::now());
            pause(2500);
            let (after, s) = (used(), t.elapsed().as_secs_f32());
            (0..3).for_each(|k| least[k] = least[k].min((after[k] - before[k]) * 100.0 / s));
        }
        least
    };
    let [a, all, ours] = calm();
    if all > 5.0 {
        workers(shell.unwrap_or_default(), 5000);
    }
    check(a < 4.0 && ours < 6.0 && !home().is_empty(), &format!("musique affichée : GlassDesk {a:.1} % d'un cœur, la barre {ours:.1} %, tout l'explorateur {all:.1} %"));
    // Une radio : ni pochette, ni artiste, ni durée.
    fake.radio("Radio en direct")?;
    pause(1500);
    let s = look(&bare, "57-radio");
    check(s.parts.len() == 4 && s.playing && s.line == 0.0 && s.parts[0].1 < 396, &format!("une radio : {:?}, sans temps ni avancée", s.parts));
    shared.config.lock().music = false;
    desk.dress();
    pause(1200);
    check(look(&bare, "49-musique-coupee").parts.len() == 3, "l'option coupée, la bulle s'en va");
    shared.config.lock().music = true;
    desk.dress();
    let t = until(5, || changed(&bare, &screen(), w!("Shell_TrayWnd")).0.len() == 4);
    check(t.is_some() && barre::explorer() == shell, &format!("remise, elle revient en {t:?}, l'explorateur tient bon"));

    // Les icônes des applications, pour voir l'ensemble.
    go(1051, 24);
    photo("54-icones");
    // Un petit écran : la bulle se fait plus petite, sans toucher les applications. Avec la météo, elle n'y tient plus.
    fake.play("Nightcall", "Kavinsky", INK)?;
    fake.be_at(107.0, 258.0)?;
    size(1024, 768);
    shared.config.lock().look = Look::Clear;
    desk.dress();
    pause(1500);
    away();
    let little = screen();
    shared.config.lock().look = Look::Island;
    desk.dress();
    pause(2500);
    let s = look(&little, "52-petit-ecran");
    let small = s.parts.first().map_or(0, |p| p.1 - p.0);
    let fits = s.parts.len() == 4 && s.parts[0].1 + 6 < s.parts[1].0 && s.buttons.len() == 3 && (small as i32) < right - left && near(s.ink, INK);
    check(fits || s.parts.len() == 3 && s.parts[0].0 < 285, &format!("petit écran : {:?}, {small} points au lieu de {}", s.parts, right - left));
    size(1920, 1080);
    fake.play("Un autre", "Quelqu'un", [40, 90, 210])?;

    // L'explorateur redémarre pendant que la musique joue.
    barre::restart_explorer();
    let back = until(40, || barre::explorer().is_some_and(|p| Some(p) != shell) && *shared.bar.lock() == Bar::Dressed && !barre::rooms().is_empty());
    let t = until(12, || changed(&bare, &screen(), w!("Shell_TrayWnd")).0.len() == 4);
    pause(1200);
    let mut s = look(&bare, "50-explorateur-relance");
    // La pochette arrive parfois après le titre. GlassDesk la relit toutes les deux secondes, quelques fois.
    let from = Instant::now();
    while !near(s.ink, [40, 90, 210]) && from.elapsed() < Duration::from_secs(7) {
        pause(900);
        s = look(&bare, "50-explorateur-relance");
    }
    check(back.is_some() && t.is_some() && near(s.ink, [40, 90, 210]), &format!("après un redémarrage de l'explorateur, la musique revient : {back:?} puis {t:?}, sa pochette {:.1?} plus tard : {:?}", from.elapsed(), s.ink));
    fake.media.SetPlaybackStatus(MediaPlaybackStatus::Closed)?;
    fake.media.SetIsEnabled(false)?;
    let t = until(6, || changed(&bare, &screen(), w!("Shell_TrayWnd")).0.len() == 3);
    check(t.is_some(), &format!("le lecteur se ferme : la bulle s'en va en {t:?}"));

    // Tout redevient comme avant, l'écart de l'heure compris : la barre doit être celle d'un explorateur tout neuf.
    let shell = barre::explorer();
    desk.close();
    pause(1500);
    away();
    let after = photo("51-apres");
    check(barre::explorer() == shell, "GlassDesk fermé, l'explorateur tient bon");
    barre::restart_explorer();
    // Certaines machines mettent longtemps à redessiner la barre.
    let t = until(45, || barre::explorer().is_some_and(|p| Some(p) != shell) && barre::is_drawn());
    pause(9000);
    away();
    let fresh = photo("55-explorateur-neuf");
    let (w, h) = (after.width(), after.height());
    // Le réseau et le son, juste à gauche de l'heure. Plus loin, Windows ajoute parfois une icône entre les deux photos.
    let other = (w - 164..w - 118).flat_map(|x| (h - 44..h - 4).map(move |y| (x, y))).filter(|(x, y)| (0..3).any(|k| fresh.get_pixel(*x, *y).0[k].abs_diff(after.get_pixel(*x, *y).0[k]) > 24)).count();
    check(t.is_some() && other < 60, &format!("la droite de la barre est bien celle de Windows ({other} points changés)"));
    Ok(())
}

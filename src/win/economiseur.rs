//! L'écran de veille en verre : l'heure sur l'écran principal, le fond seul sur les autres. Au moindre geste, il s'en va en fondu.
//!
//! Il ne demande rien à Windows : l'écran s'éteint et le PC se met en veille comme d'habitude, même pendant qu'il est là.
use super::carte::{Gpu, Moment};
use super::{ecrans, menu, veille};
use crate::app::Shared;
use crate::chiffres::{self, Faces};
use crate::menu::temps::Now;
use anyhow::{Context, Result};
use std::cell::Cell;
use std::sync::atomic::{AtomicIsize, AtomicU8, Ordering::Relaxed};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};
use windows::core::{w, Interface, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{EnumDisplaySettingsW, GetMonitorInfoW, MonitorFromWindow, DEVMODEW, ENUM_CURRENT_SETTINGS, MONITORINFO, MONITORINFOEXW, MONITOR_DEFAULTTONEAREST};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::{CallNtPowerInformation, SystemExecutionState, ES_DISPLAY_REQUIRED};
use windows::Win32::UI::Input::KeyboardAndMouse::{GetLastInputInfo, LASTINPUTINFO};
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS: PCWSTR = w!("GlassDeskEcranDeVeille");
const LEAVE: u32 = WM_APP + 1;
/// Le temps d'apparaître, de disparaître, et celui d'un chiffre pour se fondre dans le suivant. En secondes.
const COME: f32 = 0.9;
const GO: f32 = 0.45;
const MELT: f32 = 1.8;
/// Au tout début, la main est encore sur la souris : ses mouvements ne comptent pas.
const GRACE: Duration = Duration::from_millis(800);
/// Une table qui tremble n'est pas un geste. En points.
const STILL: i32 = 4;
/// Largeur de dessin la plus grande, et celle d'un PC sans vraie carte graphique.
const MOST: u32 = 2560;
const MODEST: u32 = 960;
/// La hauteur d'un chiffre : l'écran en mesure 2.
const DIGIT: f32 = 0.58;
/// Il se lance tout seul après ce temps sans geste, si on le demande.
const IDLE: Duration = Duration::from_secs(300);

/// 0 : absent. 1 : là. 2 : il s'en va.
static STATE: AtomicU8 = AtomicU8::new(0);
static WINDOW: AtomicIsize = AtomicIsize::new(0);

pub fn is_on() -> bool {
    STATE.load(Relaxed) == 1
}
/// Le lance, s'il n'est pas déjà là. `quietly` : sans qu'on l'ait demandé, donc sans rien faire que Windows prendrait pour un geste.
pub fn start(quietly: bool) {
    if is_on() {
        return;
    }
    std::thread::spawn(move || {
        // Le précédent finit peut-être de s'en aller.
        let t = Instant::now();
        while STATE.compare_exchange(0, 1, Relaxed, Relaxed).is_err() {
            if is_on() || t.elapsed() > Duration::from_secs(3) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        if let Err(e) = run(quietly) {
            crate::journal!("écran de veille : {e:#}");
        }
        WINDOW.store(0, Relaxed);
        STATE.store(0, Relaxed);
    });
}
/// Le fait partir en douceur.
pub fn stop() {
    let h = WINDOW.load(Relaxed);
    if h != 0 {
        let _ = unsafe { PostMessageW(Some(HWND(h as *mut _)), LEAVE, WPARAM(0), LPARAM(0)) };
    }
}

thread_local! {
    /// Ce qui l'a fait partir.
    static WHY: Cell<Option<&'static str>> = const { Cell::new(None) };
    /// D'où part la souris, et depuis quand il est là.
    static FROM: Cell<Option<(POINT, Instant)>> = const { Cell::new(None) };
}
/// Essais : ce qu'il montre, et ce qui l'a fait partir.
#[cfg(feature = "essai")]
pub static SEEN: parking_lot::Mutex<(String, &str)> = parking_lot::Mutex::new((String::new(), ""));
#[cfg(feature = "essai")]
pub static FRAMES: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
/// Essais : un dessin aussi fin qu'avec une vraie carte graphique, pour les photos.
#[cfg(feature = "essai")]
pub static SHARP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn cursor() -> POINT {
    let mut p = POINT::default();
    let _ = unsafe { GetCursorPos(&mut p) };
    p
}
unsafe extern "system" fn on_message(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let leave = |why| {
        if WHY.get().is_none() {
            WHY.set(Some(why));
        }
        LRESULT(0)
    };
    match m {
        WM_SETCURSOR => {
            SetCursor(None);
            return LRESULT(1);
        }
        WM_MOUSEMOVE => {
            let p = cursor();
            #[cfg(feature = "essai")]
            if let Some((from, born)) = FROM.get().filter(|f| f.0 != p) {
                println!("        écran de veille : souris de {from:?} à {p:?}, {:?}", born.elapsed());
            }
            if let Some((from, born)) = FROM.get() {
                if born.elapsed() < GRACE {
                    FROM.set(Some((p, born)));
                } else if (p.x - from.x).abs().max((p.y - from.y).abs()) > STILL {
                    return leave("la souris");
                }
            }
        }
        WM_KEYDOWN | WM_SYSKEYDOWN => return leave("une touche"),
        WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN | WM_XBUTTONDOWN | WM_MOUSEWHEEL | WM_MOUSEHWHEEL => return leave("un clic"),
        WM_ACTIVATE if wp.0 as u32 & 0xffff == WA_INACTIVE => return leave("une autre fenêtre"),
        WM_DISPLAYCHANGE => return leave("un écran a changé"),
        WM_CLOSE | WM_ENDSESSION | LEAVE => return leave("on le demande"),
        WM_ERASEBKGND => return LRESULT(1),
        // Tout le reste suit son cours, et surtout l'extinction de l'écran, que Windows demande en passant par ici.
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}

/// Un écran couvert.
struct Face {
    window: HWND,
    main: bool,
    /// La taille du dessin, agrandie ensuite à celle de l'écran.
    size: (u32, u32),
    swap: IDXGISwapChain2,
    ready: HANDLE,
    view: ID3D11RenderTargetView,
    veil: IDCompositionEffectGroup,
    /// Une image toutes les combien, au rythme de l'écran : une trentaine par seconde suffit à un mouvement si lent.
    every: u32,
    _keep: (IDCompositionTarget, IDCompositionVisual),
}
impl Drop for Face {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.ready);
            let _ = DestroyWindow(self.window);
        }
    }
}

fn pace(window: HWND) -> u32 {
    let mut i = MONITORINFOEXW::default();
    i.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let mut d = DEVMODEW { dmSize: std::mem::size_of::<DEVMODEW>() as u16, ..Default::default() };
    unsafe {
        let _ = GetMonitorInfoW(MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST), &mut i as *mut _ as *mut MONITORINFO);
        let _ = EnumDisplaySettingsW(PCWSTR(i.szDevice.as_ptr()), ENUM_CURRENT_SETTINGS, &mut d);
    }
    (d.dmDisplayFrequency.max(30) / 30).clamp(1, 4)
}

impl Face {
    fn new(gpu: &Gpu, screen: &IDCompositionDevice, e: &ecrans::Ecran) -> Result<Face> {
        let (w, h) = ((e.all.right - e.all.left).max(8) as u32, (e.all.bottom - e.all.top).max(8) as u32);
        let soft = gpu.soft;
        #[cfg(feature = "essai")]
        let soft = soft && !SHARP.load(Relaxed);
        let k = ((if soft { MODEST } else { MOST }) as f32 / w as f32).min(1.0);
        let size = (((w as f32 * k).round() as u32).max(8), ((h as f32 * k).round() as u32).max(8));
        unsafe {
            let me = GetModuleHandleW(None)?;
            // Ni dans la barre des tâches, ni dans Alt + Tab : ce n'est pas une application ouverte.
            let window = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP, CLASS, w!("Écran de veille de GlassDesk"), WS_POPUP, e.all.left, e.all.top, w as i32, h as i32, None, None, Some(me.into()), None)?;
            let make = || -> Result<Face> {
                let dxgi: IDXGIDevice = gpu.device.cast()?;
                let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
                let d = DXGI_SWAP_CHAIN_DESC1 {
                    Width: size.0,
                    Height: size.1,
                    Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                    BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                    BufferCount: 2,
                    Scaling: DXGI_SCALING_STRETCH,
                    SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                    AlphaMode: DXGI_ALPHA_MODE_IGNORE,
                    Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32,
                    ..Default::default()
                };
                let swap: IDXGISwapChain2 = factory.CreateSwapChainForComposition(&gpu.device, &d, None)?.cast()?;
                swap.SetMaximumFrameLatency(1)?;
                let target = screen.CreateTargetForHwnd(window, true)?;
                let visual = screen.CreateVisual()?;
                visual.SetContent(&swap)?;
                if k < 1.0 {
                    let grow = screen.CreateScaleTransform()?;
                    grow.SetScaleX2(w as f32 / size.0 as f32)?;
                    grow.SetScaleY2(h as f32 / size.1 as f32)?;
                    visual.SetTransform(&grow)?;
                    visual.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
                }
                // Le fondu est confié à Windows : il reste fluide, quel que soit le rythme du dessin.
                let veil = screen.CreateEffectGroup()?;
                veil.SetOpacity2(0.0)?;
                visual.SetEffect(&veil)?;
                target.SetRoot(&visual)?;
                let view = gpu.target(&swap.GetBuffer::<ID3D11Texture2D>(0)?)?;
                Ok(Face { window, main: e.main, size, ready: swap.GetFrameLatencyWaitableObject(), swap, view, veil, every: pace(window), _keep: (target, visual) })
            };
            make().inspect_err(|_| {
                let _ = DestroyWindow(window);
            })
        }
    }
    /// Passe d'une transparence à une autre, sans à-coup au départ ni à l'arrivée.
    fn fade(&self, screen: &IDCompositionDevice, from: f32, to: f32, long: f32) -> Result<()> {
        unsafe {
            let a = screen.CreateAnimation()?;
            let d = to - from;
            a.AddCubic(0.0, from, 0.0, 3.0 * d / (long * long), -2.0 * d / (long * long * long))?;
            a.End(long as f64, to)?;
            Ok(self.veil.SetOpacity(&a)?)
        }
    }
}

/// Dessine les chiffres à part : cela prend quelques centièmes de seconde, et l'image ne doit pas s'arrêter.
struct Clock {
    ask: Sender<Now>,
    got: Receiver<(String, Vec<f32>, Vec<f32>)>,
}
impl Clock {
    fn start() -> Clock {
        let ((ask, asked), (give, got)) = (channel::<Now>(), channel());
        std::thread::spawn(move || {
            let Some(faces) = Faces::load() else { return crate::journal!("écran de veille : aucune police") };
            while let Ok(n) = asked.recv() {
                if give.send((format!("{} {}", n.clock(), n.date()), faces.clock(&n.clock()), faces.date(&n.date()))).is_err() {
                    return;
                }
            }
        });
        Clock { ask, got }
    }
}

fn run(quietly: bool) -> Result<()> {
    let (gpu, born) = (Gpu::new()?, Instant::now());
    let program = gpu.program(include_bytes!(concat!(env!("OUT_DIR"), "/veille.fs")))?;
    let (field, look) = field(&gpu)?;
    let clock = Clock::start();
    let mut now = menu::moment();
    let _ = clock.ask.send(now);
    unsafe {
        let me = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.into(), lpszClassName: CLASS, ..Default::default() });
        let screen: IDCompositionDevice = DCompositionCreateDevice(&gpu.device.cast::<IDXGIDevice>()?)?;
        let faces = ecrans::all().iter().map(|e| Face::new(&gpu, &screen, e)).collect::<Result<Vec<_>>>()?;
        let first = faces.first().context("aucun écran")?.window;
        // D'où l'on part : jamais deux fois la même image.
        let base = (now.unix % 36_000) as f32;
        let (mut said, mut before, mut melt) = (String::new(), vec![], None::<Instant>);
        let draw = |f: &Face, n: usize, melt: Option<Instant>, has: bool| -> Result<()> {
            let t = born.elapsed().as_secs_f32();
            let wide = f.size.0 as f32 / f.size.1 as f32;
            // Un écran tout en hauteur : l'heure doit y tenir en largeur.
            let digit = DIGIT.min(wide * 0.52);
            let at = chiffres::wander(t, [digit * 1.86 / 2.0 / wide, digit * 0.95 / 2.0]);
            let k = melt.map_or(1.0, |m| (m.elapsed().as_secs_f32() / MELT).min(1.0));
            gpu.ctx.PSSetShaderResources(1, Some(&[Some(look.clone())]));
            gpu.draw_scene(&program, &f.view, Moment { size: [f.size.0 as f32, f.size.1 as f32], time: base + t + 371.0 * n as f32, _a: if f.main && has { digit } else { 0.0 }, mouse: at, _b: [k * k * (3.0 - 2.0 * k), 0.0] });
            #[cfg(feature = "essai")]
            if f.main {
                FRAMES.fetch_add(1, Relaxed);
                SEEN.lock().0 = format!("heure={has} x={:.4} y={:.4} fondu={k:.2} dessin={}x{}", at[0], at[1], f.size.0, f.size.1);
            }
            f.swap.Present(f.every, DXGI_PRESENT(0)).ok()?;
            Ok(())
        };
        // Une première image avant de se montrer.
        for (n, f) in faces.iter().enumerate() {
            draw(f, n, None, false)?;
            f.fade(&screen, 0.0, 1.0, COME)?;
        }
        let was = GetForegroundWindow();
        for f in &faces {
            let _ = SetWindowPos(f.window, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        }
        screen.Commit()?;
        let shown = Instant::now();
        // Devant, il reçoit la première touche, qui ne va donc nulle part ailleurs.
        if quietly {
            menu::front_quietly(first);
        } else {
            menu::front(first, false, false);
        }
        // Remise au même endroit, la souris se rend compte que la fenêtre dessous a changé : elle disparaît, sans que ce soit un geste.
        let p = cursor();
        let _ = SetCursorPos(p.x, p.y);
        (WHY.set(None), FROM.set(Some((p, shown))));
        WINDOW.store(first.0 as isize, Relaxed);

        let mut free = vec![false; faces.len()];
        let mut end = None::<Instant>;
        let (mut calm, mut m) = (Instant::now(), MSG::default());
        loop {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            if let (Some(why), None) = (WHY.get(), end) {
                STATE.store(2, Relaxed);
                #[cfg(feature = "essai")]
                {
                    SEEN.lock().1 = why;
                    println!("        écran de veille : il s'en va ({why}), {:?} après son arrivée", shown.elapsed());
                }
                let _ = why;
                let k = (shown.elapsed().as_secs_f32() / COME).min(1.0);
                for f in &faces {
                    f.fade(&screen, k * k * (3.0 - 2.0 * k), 0.0, GO)?;
                }
                screen.Commit()?;
                // La fenêtre d'avant retrouve ses touches tout de suite, sans attendre la fin du fondu.
                if faces.iter().any(|f| f.window == GetForegroundWindow()) && IsWindowVisible(was).as_bool() && !IsIconic(was).as_bool() {
                    let _ = SetForegroundWindow(was);
                }
                end = Some(Instant::now() + Duration::from_secs_f32(GO + 0.05));
            }
            if end.is_some_and(|e| Instant::now() >= e) {
                #[cfg(feature = "essai")]
                println!("        écran de veille : parti {:?} trop tard", end.map(|e| e.elapsed()).unwrap_or_default());
                return Ok(());
            }
            let n = menu::moment();
            if n.minute != now.minute || n.hour != now.hour {
                now = n;
                let _ = clock.ask.send(now);
            }
            if let Ok((words, new, date)) = clock.got.try_recv() {
                let last = if said.is_empty() { &new } else { &before };
                let all = chiffres::together(&new, last, &date);
                gpu.ctx.UpdateSubresource(&field, 0, None, all.as_ptr() as *const _, chiffres::WIDE as u32 * 16, 0);
                melt = (!said.is_empty()).then(Instant::now);
                (said, before) = (words, new);
            }
            // Un mouvement infime de temps en temps ne finit pas par compter.
            if calm.elapsed() > Duration::from_secs(3) {
                calm = Instant::now();
                FROM.set(FROM.get().map(|(_, b)| (cursor(), b)));
            }
            // Écran éteint : plus rien n'est dessiné.
            let lit = veille::SCREEN_ON.load(Relaxed);
            let waits: Vec<(usize, HANDLE)> = faces.iter().enumerate().filter(|(i, _)| lit && !free[*i]).map(|(i, f)| (i, f.ready)).collect();
            let list: Vec<HANDLE> = waits.iter().map(|w| w.1).collect();
            let left = end.map_or(if lit { 250 } else { 1000 }, |e| e.saturating_duration_since(Instant::now()).as_millis() as u32 + 1);
            let r = MsgWaitForMultipleObjectsEx(Some(&list), left, QS_ALLINPUT, MWMO_INPUTAVAILABLE).0 as usize;
            if let Some((i, _)) = waits.get(r) {
                free[*i] = true;
            }
            for (i, f) in faces.iter().enumerate() {
                if std::mem::take(&mut free[i]) {
                    draw(f, i, melt, !said.is_empty())?;
                }
            }
        }
    }
}
/// Là où la carte graphique lit les chiffres.
fn field(gpu: &Gpu) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
    let d = D3D11_TEXTURE2D_DESC { Width: chiffres::WIDE as u32, Height: chiffres::HIGH as u32, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_R32G32B32A32_FLOAT, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_SHADER_RESOURCE.0 as u32, CPUAccessFlags: 0, MiscFlags: 0 };
    let (mut t, mut v) = (None, None);
    unsafe {
        gpu.device.CreateTexture2D(&d, None, Some(&mut t))?;
        let t = t.context("texture absente")?;
        gpu.device.CreateShaderResourceView(&t, None, Some(&mut v))?;
        Ok((t, v.context("vue absente")?))
    }
}

// ---------------- Tout seul ----------------

/// Depuis combien de temps personne n'a touché au PC, et le moment de ce dernier geste.
fn idle() -> (Duration, u32) {
    let mut i = LASTINPUTINFO { cbSize: std::mem::size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
    let _ = unsafe { GetLastInputInfo(&mut i) };
    let now = unsafe { windows::Win32::System::SystemInformation::GetTickCount() };
    (Duration::from_millis(now.wrapping_sub(i.dwTime) as u64), i.dwTime)
}
/// Une vidéo, ou autre chose, demande-t-elle à Windows de garder l'écran allumé ?
fn is_watched() -> bool {
    let mut f = 0u32;
    let r = unsafe { CallNtPowerInformation(SystemExecutionState, None, 0, Some(&mut f as *mut _ as *mut _), 4) };
    r.is_ok() && f & ES_DISPLAY_REQUIRED.0 != 0
}
/// Le lance après quelques minutes sans geste, si on l'a demandé dans les réglages.
pub fn watch(shared: Arc<Shared>) {
    let after = std::env::var("GLASSDESK_REPOS").ok().filter(|_| cfg!(feature = "essai")).and_then(|s| s.parse().ok()).map_or(IDLE, Duration::from_secs);
    std::thread::spawn(move || {
        let mut done = None;
        loop {
            std::thread::sleep(Duration::from_secs(2));
            if !shared.config.lock().rest {
                continue;
            }
            let (long, last) = idle();
            // Parti sans qu'on ait touché au PC : il ne revient pas de lui-même.
            if long < after || done == Some(last) || is_on() || !veille::SCREEN_ON.load(Relaxed) || veille::is_locked() || veille::is_full() || is_watched() {
                continue;
            }
            done = Some(last);
            start(true);
        }
    });
}

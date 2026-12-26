//! Alt + Tab en verre est-il possible ? Chaque point, sur un vrai Windows.
#[allow(dead_code)]
mod outils;
use outils::*;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

static ON: AtomicBool = AtomicBool::new(false);
static TABS: AtomicU32 = AtomicU32::new(0);
static DONE: AtomicU32 = AtomicU32::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);

fn press(vk: VIRTUAL_KEY, up: bool, mark: usize) {
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, dwExtraInfo: mark, ..Default::default() } } };
    unsafe { SendInput(&[i], std::mem::size_of::<INPUT>() as i32) };
}
unsafe extern "system" fn on_key(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 && ON.load(Relaxed) {
        let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
        if k.dwExtraInfo != 0x5555 {
            if k.vkCode == VK_TAB.0 as u32 && k.flags.contains(LLKHF_ALTDOWN) {
                if down {
                    BUSY.store(true, Relaxed);
                    TABS.fetch_add(1, Relaxed);
                }
                return LRESULT(1);
            }
            if matches!(VIRTUAL_KEY(k.vkCode as u16), VK_LMENU | VK_RMENU | VK_MENU) && !down && BUSY.swap(false, Relaxed) {
                DONE.fetch_add(1, Relaxed);
                // Une touche qui n'existe pas : l'application d'avant ne croit pas qu'on ouvre son menu.
                press(VIRTUAL_KEY(0xE8), false, 0x5555);
                press(VIRTUAL_KEY(0xE8), true, 0x5555);
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}
fn hook() {
    std::thread::spawn(|| unsafe {
        let _h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), GetModuleHandleW(None).ok().map(|m| m.into()), 0);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
}

fn title(h: HWND) -> String {
    let mut t = [0u16; 256];
    unsafe { GetWindowTextW(h, &mut t) };
    text(&t)
}
/// Les fenêtres d'Alt + Tab : la règle de Windows.
fn list() -> Vec<HWND> {
    windows()
        .into_iter()
        .filter(|h| unsafe {
            if !IsWindowVisible(*h).as_bool() || is_cloaked(*h) || title(*h).is_empty() {
                return false;
            }
            let ex = WINDOW_EX_STYLE(GetWindowLongPtrW(*h, GWL_EXSTYLE) as u32);
            if ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE) && !ex.contains(WS_EX_APPWINDOW) {
                return false;
            }
            let mut walk = GetAncestor(*h, GA_ROOTOWNER);
            loop {
                let next = GetLastActivePopup(walk);
                if next == walk || IsWindowVisible(next).as_bool() {
                    walk = next;
                    break;
                }
                walk = next;
            }
            walk == *h || ex.contains(WS_EX_APPWINDOW)
        })
        .collect()
}

unsafe extern "system" fn plain(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    DefWindowProcW(h, m, wp, lp)
}
/// Un fil avec ses fenêtres, qui répond aux messages.
fn on_ui<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    let (tell, told) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tell.send(f());
        let mut m = MSG::default();
        unsafe {
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                DispatchMessageW(&m);
            }
        }
    });
    told.recv().unwrap()
}
/// Une fenêtre qui porte les aperçus, de trois façons différentes.
fn carrier(way: usize, r: RECT) -> HWND {
    let h = on_ui(move || unsafe {
        let me = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: me.into(), lpszClassName: w!("SondeAppercus"), hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0), ..Default::default() });
        let ex = WS_EX_TOPMOST | WS_EX_TOOLWINDOW | [WS_EX_NOREDIRECTIONBITMAP, WS_EX_LAYERED, WINDOW_EX_STYLE(0)][way];
        let h = CreateWindowExW(ex, w!("SondeAppercus"), w!("Aperçus"), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, Some(me.into()), None).unwrap_or_default();
        if way == 1 {
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_COLORKEY | LWA_ALPHA);
        }
        if way == 2 {
            let m = MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 };
            let _ = DwmExtendFrameIntoClientArea(h, &m);
        }
        h.0 as isize
    });
    HWND(h as *mut _)
}
/// Par-dessus : un panneau à moitié transparent, avec des trous arrondis.
fn glass(r: RECT, holes: Vec<RECT>) -> HWND {
    let h = on_ui(move || unsafe {
        let me = GetModuleHandleW(None).unwrap_or_default();
        let (wd, ht) = (r.right - r.left, r.bottom - r.top);
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: me.into(), lpszClassName: w!("SondeVerre"), ..Default::default() });
        let h = CreateWindowExW(WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED, w!("SondeVerre"), w!("Verre"), WS_POPUP, r.left, r.top, wd, ht, None, None, Some(me.into()), None).unwrap_or_default();
        let dc = GetDC(None);
        let mem = CreateCompatibleDC(Some(dc));
        let bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: wd, biHeight: -ht, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let bmp = CreateDIBSection(Some(mem), &bi, DIB_RGB_COLORS, &mut bits, None, 0).unwrap_or_default();
        let old = SelectObject(mem, bmp.into());
        let px = std::slice::from_raw_parts_mut(bits as *mut u8, (wd * ht * 4) as usize);
        for y in 0..ht {
            for x in 0..wd {
                // Distance au bord d'un trou arrondi de 14 points.
                let d = holes.iter().map(|q| {
                    let (cx, cy) = ((q.left + q.right) as f32 / 2.0, (q.top + q.bottom) as f32 / 2.0);
                    let (ax, ay) = ((x as f32 + 0.5 - cx).abs() - (q.right - q.left) as f32 / 2.0 + 14.0, (y as f32 + 0.5 - cy).abs() - (q.bottom - q.top) as f32 / 2.0 + 14.0);
                    ax.max(0.0).hypot(ay.max(0.0)) + ax.max(ay).min(0.0) - 14.0
                }).fold(1e9, f32::min);
                let a = (d + 0.5).clamp(0.0, 1.0) * 0.86;
                let p = ((y * wd + x) * 4) as usize;
                let v = (34.0 * a) as u8;
                px[p..p + 4].copy_from_slice(&[v, v, v, (a * 255.0) as u8]);
            }
        }
        let (size, zero, to) = (SIZE { cx: wd, cy: ht }, POINT::default(), POINT { x: r.left, y: r.top });
        let b = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8, ..Default::default() };
        let _ = UpdateLayeredWindow(h, Some(dc), Some(&to), Some(&size), Some(mem), Some(&zero), COLORREF(0), Some(&b), ULW_ALPHA);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, dc);
        h.0 as isize
    });
    HWND(h as *mut _)
}
fn holes(n: usize) -> Vec<RECT> {
    (0..n).map(|i| RECT { left: 30 + 270 * i as i32, top: 40, right: 270 + 270 * i as i32, bottom: 200 }).collect()
}
fn show(h: HWND, on: bool) {
    unsafe {
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | if on { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW });
    }
}
fn thumbs(on: HWND, all: &[HWND], at: &[RECT]) -> Vec<isize> {
    all.iter().zip(at).filter_map(|(h, r)| unsafe {
        let t = match DwmRegisterThumbnail(on, *h) {
            Ok(t) => t,
            Err(e) => {
                println!("        refusé pour {} : {e}", describe(*h));
                return None;
            }
        };
        let s = DwmQueryThumbnailSourceSize(t).unwrap_or_default();
        let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY | DWM_TNP_SOURCECLIENTAREAONLY, rcDestination: *r, opacity: 255, fVisible: true.into(), fSourceClientAreaOnly: false.into(), ..Default::default() };
        let ok = DwmUpdateThumbnailProperties(t, &p);
        println!("        aperçu de {} : {}x{}, {ok:?}", title(*h), s.cx, s.cy);
        Some(t)
    }).collect()
}

fn alt_tab(hold: u64, tabs: usize) {
    press(VK_LMENU, false, 0);
    pause(30);
    for _ in 0..tabs {
        press(VK_TAB, false, 0);
        pause(30);
        press(VK_TAB, true, 0);
        pause(60);
    }
    pause(hold);
}
fn release() {
    press(VK_LMENU, true, 0);
    pause(500);
}
fn new_since(had: &[String]) -> Vec<String> {
    shown().into_iter().filter(|s| !had.contains(s)).collect()
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
    }
    let start = |f: &str, a: &str| unsafe {
        let (f, a) = (wide(f), wide(a));
        ShellExecuteW(None, w!("open"), PCWSTR(f.as_ptr()), PCWSTR(a.as_ptr()), None, SW_SHOWNORMAL);
    };
    start("notepad.exe", "");
    pause(4000);
    type_all(&["ecrire:bonjour alt tab".into()]);
    start("msedge.exe", "--no-first-run --new-window data:text/html,<body%20style='background:orange;font:80px%20sans-serif'>Navigateur");
    pause(7000);
    start("explorer.exe", "C:\\Windows");
    pause(4000);
    let all = list();
    println!("--- les fenêtres d'Alt + Tab");
    all.iter().for_each(|h| println!("        {}", describe(*h)));
    let had = shown();

    println!("--- celui de Windows");
    alt_tab(900, 1);
    println!("        apparu : {:?}", new_since(&had));
    photo("a1-celui-de-windows");
    release();
    println!("        devant ensuite : {}", describe(front()));

    println!("--- Tab avalé");
    hook();
    pause(400);
    ON.store(true, Relaxed);
    let before = front();
    alt_tab(900, 2);
    let new = new_since(&had);
    photo("a2-tab-avale");
    release();
    println!("SONDE Tab vu {} fois, relâché {} fois ; apparu {new:?} ; devant inchangé : {}", TABS.load(Relaxed), DONE.load(Relaxed), front() == before);
    // Le menu de l'application s'est-il ouvert ? Alt seul le fait dans l'explorateur et le bloc-notes.
    let mut g = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    let _ = unsafe { GetGUIThreadInfo(0, &mut g) };
    println!("SONDE menu de l'application ouvert : {}", g.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0) != 0);

    println!("--- les aperçus");
    let all: Vec<HWND> = list();
    if let Some(e) = all.iter().find(|h| title(**h).contains("Windows") || describe(**h).contains("CabinetWClass")) {
        unsafe {
            let _ = ShowWindow(*e, SW_MINIMIZE);
        }
        println!("        réduite : {}", describe(*e));
    }
    pause(900);
    let t = Instant::now();
    let all: Vec<HWND> = list();
    println!("SONDE liste de {} fenêtres en {:?}", all.len(), t.elapsed());
    let all: Vec<HWND> = all.into_iter().take(3).collect();
    let r = RECT { left: 60, top: 160, right: 60 + 840, bottom: 160 + 250 };
    for (way, name) in ["sans surface", "calque", "verre de Windows"].iter().enumerate() {
        println!("--- {name}");
        let c = carrier(way, r);
        let t = Instant::now();
        let v = thumbs(c, &all, &holes(3));
        show(c, true);
        println!("SONDE {name} : {} aperçus en {:?}", v.len(), t.elapsed());
        pause(700);
        photo(&format!("b{way}-apercus"));
        let g = glass(r, holes(3));
        show(g, true);
        pause(700);
        photo(&format!("c{way}-avec-verre"));
        // À moitié transparents, pour le fondu.
        for t in &v {
            let p = DWM_THUMBNAIL_PROPERTIES { dwFlags: DWM_TNP_OPACITY, opacity: 110, ..Default::default() };
            let _ = unsafe { DwmUpdateThumbnailProperties(*t, &p) };
        }
        pause(400);
        photo(&format!("d{way}-moitie"));
        show(g, false);
        show(c, false);
        for t in v {
            let _ = unsafe { DwmUnregisterThumbnail(t) };
        }
    }

    println!("--- ouvrir une fenêtre");
    for h in &all {
        for way in ["SetForegroundWindow", "SwitchToThisWindow"] {
            let other = all.iter().find(|o| *o != h).copied().unwrap_or_default();
            unsafe { SwitchToThisWindow(other, true) };
            pause(700);
            let small = unsafe { IsIconic(*h) }.as_bool();
            alt_tab(120, 1);
            press(VK_LMENU, true, 0);
            let t = Instant::now();
            unsafe {
                if way == "SwitchToThisWindow" {
                    SwitchToThisWindow(*h, true);
                } else {
                    if small {
                        let _ = ShowWindow(*h, SW_RESTORE);
                    }
                    let _ = SetForegroundWindow(*h);
                }
            }
            let ok = until(1500, || front() == *h);
            println!("SONDE {way} : {} (réduite {small}) devant en {ok:?} ms, appel {:?}", title(*h), t.elapsed());
            pause(500);
        }
        unsafe {
            let _ = ShowWindow(*h, SW_MINIMIZE);
        }
        pause(500);
    }
}

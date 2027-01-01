#![cfg(windows)]
#[allow(dead_code)]
mod outils;
use outils::*;
use windows::core::{s, w, BOOL, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Une mire derrière tout : des bandes de couleurs vives, pour voir ce qui laisse passer la lumière.
fn backdrop() {
    unsafe extern "system" fn paint(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        if m == WM_PAINT {
            let mut p = PAINTSTRUCT::default();
            let dc = BeginPaint(h, &mut p);
            let (mut r, mut i) = (RECT::default(), 0);
            let _ = GetClientRect(h, &mut r);
            let all = [0x3030E0u32, 0x30C0F0, 0x40C040, 0xE0A030, 0xD04090, 0xF0F0F0];
            while i * 90 < r.right {
                let b = CreateSolidBrush(COLORREF(all[i as usize % all.len()]));
                FillRect(dc, &RECT { left: i * 90, top: 0, right: i * 90 + 90, bottom: r.bottom }, b);
                let _ = DeleteObject(b.into());
                i += 1;
            }
            let _ = EndPaint(h, &p);
            return LRESULT(0);
        }
        DefWindowProcW(h, m, w, l)
    }
    std::thread::spawn(|| unsafe {
        let me = GetModuleHandleW(None).unwrap();
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(paint), hInstance: me.into(), lpszClassName: w!("SondeMire"), ..Default::default() });
        let (x, y) = screen();
        let _ = CreateWindowExW(WS_EX_NOACTIVATE, w!("SondeMire"), w!("mire"), WS_POPUP | WS_VISIBLE, 0, 0, x, y - 48, None, None, Some(me.into()), None);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
    pause(500);
}
fn folders() -> Vec<HWND> {
    windows().into_iter().filter(|h| describe(*h).contains("/ CabinetWClass /") && unsafe { IsWindowVisible(*h) }.as_bool()).collect()
}
fn open(what: &str) -> HWND {
    let old = folders();
    let _ = std::process::Command::new("explorer.exe").arg(what).spawn();
    let mut new = HWND::default();
    let t = until(15000, || {
        new = folders().into_iter().find(|h| !old.contains(h)).unwrap_or_default();
        !new.is_invalid()
    });
    println!("ouvert {what} en {t:?} ms : {}", describe(new));
    pause(2500);
    unsafe {
        let _ = MoveWindow(new, 40, 30, 940, 620, true);
        let _ = SetForegroundWindow(new);
    }
    pause(1500);
    new
}
fn tree(h: HWND, depth: usize) {
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        let (mut c, mut t) = ([0u16; 128], [0u16; 64]);
        GetClassNameW(h, &mut c);
        GetWindowTextW(h, &mut t);
        println!("{}{} « {} » {}x{} en {},{} style {:08x} ex {:08x} fil {}{}", "  ".repeat(depth), text(&c), text(&t), r.right - r.left, r.bottom - r.top, r.left, r.top, GetWindowLongW(h, GWL_STYLE), GetWindowLongW(h, GWL_EXSTYLE), GetWindowThreadProcessId(h, None), if IsWindowVisible(h).as_bool() { "" } else { " CACHÉE" });
        let mut k = GetWindow(h, GW_CHILD).unwrap_or_default();
        while !k.is_invalid() {
            tree(k, depth + 1);
            k = GetWindow(k, GW_HWNDNEXT).unwrap_or_default();
        }
    }
}
fn door() -> Option<HWND> {
    unsafe { FindWindowExW(Some(HWND_MESSAGE), None, w!("SondePorte"), None) }.ok().filter(|h| !h.is_invalid())
}
fn order(n: u32, v: usize) {
    if let Some(d) = door() {
        let r = unsafe { SendMessageTimeoutW(d, WM_APP + n, WPARAM(v), LPARAM(0), SMTO_NORMAL, 20000, None) };
        println!("ordre {n} {v} : {}", r.0);
    } else {
        println!("ordre {n} {v} : pas de porte");
    }
}
fn redraw(h: HWND) {
    unsafe {
        let _ = RedrawWindow(Some(h), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN | RDW_FRAME | RDW_UPDATENOW);
    }
    pause(1200);
}
fn inject(h: HWND) {
    unsafe {
        let path = std::env::current_exe().unwrap().with_file_name("intrus.dll");
        let p = wide(&path.display().to_string());
        let m = LoadLibraryW(PCWSTR(p.as_ptr())).expect("bibliothèque");
        let f: HOOKPROC = std::mem::transmute(GetProcAddress(m, s!("entrer")));
        let thread = GetWindowThreadProcessId(h, None);
        let k = SetWindowsHookExW(WH_GETMESSAGE, f, Some(m.into()), thread);
        println!("crochet : {k:?}");
        let t = until(5000, || {
            let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
            door().is_some()
        });
        println!("entré en {t:?} ms");
        if let Ok(k) = k {
            let _ = UnhookWindowsHookEx(k);
        }
    }
}
fn backdrop_type(h: HWND, v: i32) {
    let (mut now, r) = (0i32, unsafe { DwmSetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &v as *const _ as *const _, 4) });
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &mut now as *mut _ as *mut _, 4);
    }
    println!("fond de Windows {v} : {r:?}, maintenant {now}");
}
fn extend(h: HWND, v: i32) {
    let m = MARGINS { cxLeftWidth: v, cxRightWidth: v, cyTopHeight: v, cyBottomHeight: v };
    println!("cadre étendu {v} : {:?}", unsafe { DwmExtendFrameIntoClientArea(h, &m) });
}
fn accent(h: HWND, state: u32, flags: u32, color: u32) {
    #[repr(C)]
    struct Policy(u32, u32, u32, u32);
    #[repr(C)]
    struct Data(u32, *mut Policy, usize);
    unsafe {
        let f = GetProcAddress(GetModuleHandleW(w!("user32.dll")).unwrap(), s!("SetWindowCompositionAttribute")).unwrap();
        let f: unsafe extern "system" fn(HWND, *mut Data) -> BOOL = std::mem::transmute(f);
        let mut p = Policy(state, flags, color, 0);
        println!("accent {state} {color:08x} : {:?}", f(h, &mut Data(19, &mut p, 16)));
    }
}
fn main() {
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    println!("écran {:?}", screen());
    let d = "C:\\Sonde";
    for n in ["Musique", "Photos", "Projets"] {
        let _ = std::fs::create_dir_all(format!("{d}\\{n}"));
    }
    for n in ["Notes.txt", "Liste.csv", "Page.html", "Archive.zip", "Reglages.ini", "Lettre.rtf"] {
        let _ = std::fs::write(format!("{d}\\{n}"), "bonjour");
    }
    backdrop();
    let h = open(d);
    photo("1-avant");
    tree(h, 0);
    println!("fond de départ :");
    let mut now = 0i32;
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_SYSTEMBACKDROP_TYPE, &mut now as *mut _ as *mut _, 4);
    }
    println!("    {now}");
    inject(h);
    order(4, 0);
    pause(4000);
    order(5, 0);
    pause(1500);
    order(1, 0);
    redraw(h);
    order(2, 1);
    // Une fenêtre neuve, peinte du début à la fin sous nos yeux.
    unsafe {
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    pause(1500);
    let h = open(d);
    order(1, 0);
    order(2, 2);
    order(5, 0);
    pause(1500);
    photo("2-accroche");
    order(3, 1);
    redraw(h);
    photo("3-trous");
    extend(h, -1);
    redraw(h);
    photo("4-etendu");
    backdrop_type(h, 3);
    redraw(h);
    photo("5-acrylique");
    backdrop_type(h, 1);
    accent(h, 4, 0, 0x99100C0C);
    redraw(h);
    photo("6-accent");
    accent(h, 3, 0, 0x66000000);
    redraw(h);
    photo("7-flou");
    order(2, 3);
    unsafe {
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    pause(1500);
    let h = open("shell:MyComputerFolder");
    accent(h, 4, 0, 0x99100C0C);
    extend(h, -1);
    redraw(h);
    photo("8-pc");
    order(5, 0);
    pause(1500);
    println!("explorateur toujours là : {}", folders().len());
}

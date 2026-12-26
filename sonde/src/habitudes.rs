//! Comment se comporte celui de Windows, dans les cas délicats ? Pour que le nôtre fasse pareil.
#[allow(dead_code)]
mod outils;
use outils::*;
use std::sync::atomic::{AtomicIsize, Ordering::Relaxed};
use std::time::Instant;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

fn press(vk: VIRTUAL_KEY, up: bool) {
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    let i = INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } };
    unsafe { SendInput(&[i], std::mem::size_of::<INPUT>() as i32) };
}
fn tap(vk: VIRTUAL_KEY) {
    press(vk, false);
    pause(25);
    press(vk, true);
    pause(25);
}
unsafe extern "system" fn plain(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match m {
        WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP | WM_SYSCOMMAND | WM_ACTIVATE => println!("        [{}] message {m:04x} {:x} {:x}", title(h), wp.0, lp.0),
        _ => {}
    }
    DefWindowProcW(h, m, wp, lp)
}
fn title(h: HWND) -> String {
    let mut t = [0u16; 256];
    unsafe { GetWindowTextW(h, &mut t) };
    text(&t)
}
static OWNER: AtomicIsize = AtomicIsize::new(0);
/// Une fenêtre ordinaire, d'une couleur, sur son propre fil.
fn window(name: &'static str, color: u32, at: (i32, i32), ex: WINDOW_EX_STYLE, owner: Option<HWND>) -> HWND {
    let (tell, told) = std::sync::mpsc::channel();
    let owner = owner.map(|h| h.0 as isize);
    std::thread::spawn(move || unsafe {
        let me = GetModuleHandleW(None).unwrap_or_default();
        let class = wide(&format!("Sonde{name}"));
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(plain), hInstance: me.into(), lpszClassName: PCWSTR(class.as_ptr()), hbrBackground: CreateSolidBrush(COLORREF(color)), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), hIcon: LoadIconW(None, IDI_INFORMATION).unwrap_or_default(), ..Default::default() });
        let t = wide(name);
        let h = CreateWindowExW(ex, PCWSTR(class.as_ptr()), PCWSTR(t.as_ptr()), WS_OVERLAPPEDWINDOW | WS_VISIBLE, at.0, at.1, 420, 300, owner.map(|o| HWND(o as *mut _)), None, Some(me.into()), None).unwrap_or_default();
        let _ = tell.send(h.0 as isize);
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    });
    let h = HWND(told.recv().unwrap() as *mut _);
    pause(500);
    h
}
fn switcher() -> Option<HWND> {
    windows().into_iter().find(|h| describe(*h).contains("XamlExplorerHostIslandWindow") && unsafe { IsWindowVisible(*h) }.as_bool() && !is_cloaked(*h))
}
/// Ouvre celui de Windows, le photographie, et dit laquelle passe devant.
fn look(name: &str, tabs: usize) {
    println!("--- {name} (devant : {})", describe(front()));
    press(VK_LMENU, false);
    pause(30);
    let t = Instant::now();
    press(VK_TAB, false);
    let seen = until(1500, || switcher().is_some());
    println!("SONDE {name} : visible en {seen:?} ms ({:?}), devant pendant ce temps : {}", t.elapsed(), describe(front()));
    pause(25);
    press(VK_TAB, true);
    for _ in 1..tabs {
        tap(VK_TAB);
        pause(120);
    }
    pause(650);
    photo(name);
    press(VK_LMENU, true);
    pause(700);
    println!("SONDE {name} : ensuite devant, {}", describe(front()));
}

fn main() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let a = window("Alpha", 0x3030c0, (40, 40), WINDOW_EX_STYLE(0), None);
    let b = window("Bravo", 0x30a030, (120, 90), WINDOW_EX_STYLE(0), None);
    let c = window("Charlie", 0xc06030, (200, 140), WINDOW_EX_STYLE(0), None);
    let _ = (a, OWNER.load(Relaxed));
    look("1-trois-fenetres", 1);
    look("2-deux-tabs", 2);

    println!("--- touche rapide, 30 ms");
    for _ in 0..3 {
        let before = front();
        press(VK_LMENU, false);
        pause(20);
        let t = Instant::now();
        press(VK_TAB, false);
        pause(15);
        press(VK_TAB, true);
        pause(15);
        press(VK_LMENU, true);
        let seen = until(120, || switcher().is_some());
        let changed = until(800, || front() != before);
        println!("SONDE rapide : panneau vu {seen:?}, devant changé {changed:?} ms ({:?}) : {}", t.elapsed(), describe(front()));
        pause(500);
    }

    // Une boîte de dialogue : la fenêtre à qui elle appartient est grisée.
    unsafe {
        SwitchToThisWindow(b, true);
        pause(400);
        let d = window("Dialogue de Bravo", 0x40c0e0, (260, 200), WS_EX_DLGMODALFRAME, Some(b));
        let _ = EnableWindow(b, false);
        look("3-avec-une-boite-de-dialogue", 1);
        look("4-et-retour", 1);
        let _ = EnableWindow(b, true);
        let _ = PostMessageW(Some(d), WM_CLOSE, WPARAM(0), LPARAM(0));
        pause(400);
    }
    // Réduite : où se range-t-elle ?
    unsafe {
        SwitchToThisWindow(a, true);
        pause(400);
        SwitchToThisWindow(c, true);
        pause(400);
        let _ = ShowWindow(c, SW_MINIMIZE);
        pause(600);
    }
    look("5-charlie-reduite", 1);
    // Toujours au-dessus, mais pas la dernière utilisée.
    let t = window("Dessus", 0x20c0c0, (500, 60), WS_EX_TOPMOST, None);
    unsafe {
        SwitchToThisWindow(a, true);
        pause(400);
        SwitchToThisWindow(b, true);
        pause(400);
    }
    look("6-toujours-au-dessus", 1);
    let _ = t;
    // Le bureau devant.
    unsafe {
        let desk = FindWindowW(w!("Progman"), None).unwrap_or_default();
        SwitchToThisWindow(desk, true);
        pause(500);
    }
    look("7-bureau-devant", 1);
    // Tout réduit.
    unsafe {
        for h in [a, b, c, t] {
            let _ = ShowWindow(h, SW_MINIMIZE);
        }
        pause(600);
    }
    look("8-tout-reduit", 1);
    // Échap, puis Alt relâché.
    unsafe {
        SwitchToThisWindow(a, true);
        pause(400);
        SwitchToThisWindow(b, true);
        pause(400);
    }
    println!("--- Échap (devant : {})", describe(front()));
    press(VK_LMENU, false);
    pause(30);
    tap(VK_TAB);
    pause(500);
    tap(VK_ESCAPE);
    pause(300);
    println!("SONDE échap : devant {}", describe(front()));
    press(VK_LMENU, true);
    pause(400);
    println!("SONDE échap, Alt relâché : devant {}", describe(front()));
    // Tab gardé enfoncé.
    println!("--- Tab gardé");
    press(VK_LMENU, false);
    pause(30);
    for _ in 0..12 {
        press(VK_TAB, false);
        pause(33);
    }
    pause(300);
    photo("9-tab-garde");
    press(VK_TAB, true);
    press(VK_LMENU, true);
    pause(500);
    println!("SONDE Tab gardé : devant {}", describe(front()));
}

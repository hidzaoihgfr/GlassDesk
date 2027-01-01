//! Ce dont les essais ont besoin : photos, vraies touches, vrais clics, et l'état du menu de Windows.
use std::time::{Duration, Instant};
use windows::core::{w, BOOL};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub fn pause(ms: u64) {
    std::thread::sleep(Duration::from_millis(ms));
}
pub fn until(ms: u64, mut ok: impl FnMut() -> bool) -> Option<u128> {
    let t = Instant::now();
    while t.elapsed() < Duration::from_millis(ms) {
        if ok() {
            return Some(t.elapsed().as_millis());
        }
        pause(20);
    }
    None
}
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub fn text(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}
pub fn screen() -> (i32, i32) {
    unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) }
}

#[allow(dead_code)]
pub fn photo(name: &str) {
    let (w, h) = unsafe { (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    photo_of(name, 0, 0, w, h)
}
pub fn photo_of(name: &str, x: i32, y: i32, w: i32, h: i32) {
    unsafe {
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
        let i = image::RgbImage::from_raw(w as u32, h as u32, px.chunks(4).flat_map(|p| [p[2], p[1], p[0]]).collect()).unwrap_or_default();
        let _ = std::fs::create_dir_all("essai");
        if let Ok(f) = std::fs::File::create(format!("essai/{name}.jpg")) {
            let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(f, 82).encode_image(&i);
        }
    }
    println!("        photo {name}");
}

pub fn program(pid: u32) -> String {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return "?".into() };
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        if ok { text(&b[..n as usize]).rsplit('\\').next().unwrap_or("?").to_string() } else { "?".into() }
    }
}
/// Une fenêtre, telle qu'on la reconnaît : programme, genre et titre.
pub fn describe(h: HWND) -> String {
    if h.is_invalid() {
        return "rien".into();
    }
    let (mut pid, mut c, mut t) = (0, [0u16; 128], [0u16; 128]);
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        GetClassNameW(h, &mut c);
        GetWindowTextW(h, &mut t);
    }
    format!("{} / {} / {}", program(pid), text(&c), text(&t))
}
pub fn front() -> HWND {
    unsafe { GetForegroundWindow() }
}
pub fn is_cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut _ as *mut _, 4);
    }
    v != 0
}
pub fn windows() -> Vec<HWND> {
    unsafe extern "system" fn one(h: HWND, to: LPARAM) -> BOOL {
        (*(to.0 as *mut Vec<HWND>)).push(h);
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    unsafe {
        let _ = EnumWindows(Some(one), LPARAM(&mut v as *mut _ as isize));
    }
    v
}
/// Les fenêtres vraiment affichées.
pub fn shown() -> Vec<String> {
    windows().into_iter().filter(|h| unsafe { IsWindowVisible(*h) }.as_bool() && !is_cloaked(*h)).map(describe).collect()
}

/// Le menu Démarrer de Windows est-il ouvert ? Deux avis : celui de Windows, et sa fenêtre à l'écran.
pub fn start_menu() -> (bool, bool) {
    let says = unsafe { CoCreateInstance::<_, IAppVisibility>(&AppVisibility, None, CLSCTX_ALL).and_then(|a| a.IsLauncherVisible()) }.is_ok_and(|b| b.as_bool());
    let seen = shown().iter().any(|s| s.starts_with("StartMenuExperienceHost.exe") || s.starts_with("SearchHost.exe"));
    (says, seen)
}
/// Notre menu est-il affiché, et devant ?
pub fn ours() -> (bool, bool) {
    match unsafe { FindWindowW(w!("SondeMenu"), None) } {
        Ok(h) => (unsafe { IsWindowVisible(h) }.as_bool(), front() == h),
        Err(_) => (false, false),
    }
}

fn send(i: INPUT) {
    unsafe { SendInput(&[i], std::mem::size_of::<INPUT>() as i32) };
}
fn key(vk: VIRTUAL_KEY, up: bool) {
    let scan = unsafe { MapVirtualKeyW(vk.0 as u32, MAPVK_VK_TO_VSC) } as u16;
    let mut f = if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) };
    if matches!(vk, VK_LWIN | VK_RWIN) {
        f |= KEYEVENTF_EXTENDEDKEY;
    }
    send(INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: scan, dwFlags: f, ..Default::default() } } });
}
fn mouse(f: MOUSE_EVENT_FLAGS, x: i32, y: i32) {
    send(INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: x, dy: y, dwFlags: f, ..Default::default() } } });
}
fn named(k: &str) -> VIRTUAL_KEY {
    match k {
        "win" => VK_LWIN,
        "maj" => VK_SHIFT,
        "ctrl" => VK_CONTROL,
        "esc" => VK_ESCAPE,
        "entree" => VK_RETURN,
        _ => VIRTUAL_KEY(k.to_uppercase().bytes().next().unwrap_or(b'A') as u16),
    }
}
/// De vraies touches et de vrais clics, un par un : « win », « win+e », « ecrire:note », « clic:x,y », « droit:x,y », « tenir:win,1500 ».
pub fn type_all(list: &[String]) {
    for s in list {
        if let Some(t) = s.strip_prefix("ecrire:") {
            for c in t.chars() {
                key(named(&c.to_string()), false);
                pause(12);
                key(named(&c.to_string()), true);
                pause(12);
            }
        } else if let Some(at) = s.strip_prefix("clic:").or(s.strip_prefix("droit:")) {
            let n: Vec<i32> = at.split(',').filter_map(|v| v.parse().ok()).collect();
            let (w, h) = screen();
            let to = |v: i32, m: i32| (v * 65536 + 32768) / m;
            for k in [24, 12, 4, 0] {
                mouse(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, to(n[0] + k, w), to(n[1], h));
                pause(25);
            }
            pause(200);
            let right = s.starts_with("droit");
            mouse(if right { MOUSEEVENTF_RIGHTDOWN } else { MOUSEEVENTF_LEFTDOWN }, 0, 0);
            pause(60);
            mouse(if right { MOUSEEVENTF_RIGHTUP } else { MOUSEEVENTF_LEFTUP }, 0, 0);
        } else if let Some(t) = s.strip_prefix("tenir:") {
            let (k, ms) = t.split_once(',').unwrap_or((t, "800"));
            key(named(k), false);
            pause(ms.parse().unwrap_or(800));
            key(named(k), true);
        } else {
            let all: Vec<VIRTUAL_KEY> = s.split('+').map(named).collect();
            for k in &all {
                key(*k, false);
                pause(25);
            }
            for k in all.iter().rev() {
                key(*k, true);
                pause(25);
            }
        }
        pause(60);
    }
}

/// Le niveau de droits de ce programme : 0x2000 ordinaire, 0x3000 administrateur.
pub fn integrity() -> u32 {
    use windows::Win32::Security::*;
    unsafe {
        let (mut t, mut b, mut n) = (HANDLE::default(), [0u8; 256], 0);
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() || GetTokenInformation(t, TokenIntegrityLevel, Some(b.as_mut_ptr() as *mut _), 256, &mut n).is_err() {
            return 0;
        }
        let l = &*(b.as_ptr() as *const TOKEN_MANDATORY_LABEL);
        *GetSidSubAuthority(l.Label.Sid, *GetSidSubAuthorityCount(l.Label.Sid) as u32 - 1)
    }
}
pub fn my_token() -> windows::core::Result<HANDLE> {
    let mut t = HANDLE::default();
    unsafe { OpenProcessToken(GetCurrentProcess(), windows::Win32::Security::TOKEN_ALL_ACCESS, &mut t)? };
    Ok(t)
}

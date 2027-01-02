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
fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}
fn doors() -> Vec<HWND> {
    let (mut v, mut last) = (vec![], None);
    while let Ok(h) = unsafe { FindWindowExW(Some(HWND_MESSAGE), last, w!("GlassDeskDossiers1"), None) } {
        if h.is_invalid() || v.contains(&h) {
            break;
        }
        v.push(h);
        last = Some(h);
    }
    v
}
fn door_in(p: u32) -> Option<HWND> {
    doors().into_iter().find(|d| pid(*d) == p)
}
fn order(h: HWND, n: u32, v: usize) {
    if let Some(d) = door_in(pid(h)) {
        let r = unsafe { SendMessageTimeoutW(d, WM_APP + n, WPARAM(v), LPARAM(std::process::id() as isize), SMTO_NORMAL, 20000, None) };
        println!("ordre {n} {v} au programme {} : {}", pid(h), r.0);
    } else {
        println!("ordre {n} {v} : pas de porte dans {}", pid(h));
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
        let path = std::env::current_exe().unwrap().with_file_name("dossiers.dll");
        let p = wide(&path.display().to_string());
        let m = LoadLibraryW(PCWSTR(p.as_ptr())).expect("bibliothèque");
        let f: HOOKPROC = std::mem::transmute(GetProcAddress(m, s!("entrer")));
        let thread = GetWindowThreadProcessId(h, None);
        let k = SetWindowsHookExW(WH_GETMESSAGE, f, Some(m.into()), thread);
        println!("crochet : {k:?}");
        let t = until(5000, || {
            let _ = PostMessageW(Some(h), WM_NULL, WPARAM(0), LPARAM(0));
            door_in(pid(h)).is_some()
        });
        println!("entré dans {} en {t:?} ms", pid(h));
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
/// Une photo de cette fenêtre, avec un peu de ce qui l'entoure.
fn shot(h: HWND, name: &str) {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    photo_of(name, (r.left - 20).max(0), (r.top - 20).max(0), r.right - r.left + 40, r.bottom - r.top + 40);
}
fn point(x: i32, y: i32, click: bool) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe {
        let _ = SetCursorPos(x - 3, y);
        pause(60);
        let _ = SetCursorPos(x, y);
        pause(60);
        if click {
            for f in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
                SendInput(&[INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: f, ..Default::default() } } }], std::mem::size_of::<INPUT>() as i32);
                pause(60);
            }
        }
    }
    pause(500);
}
fn close(h: HWND) {
    unsafe {
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    pause(1200);
}
fn main() {
    unsafe {
        let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let bar = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.unwrap_or_default();
    println!("écran {:?}, barre dans {}", screen(), pid(bar));
    let d = "C:\\Sonde";
    for n in ["Musique", "Photos", "Projets"] {
        let _ = std::fs::create_dir_all(format!("{d}\\{n}"));
    }
    for n in 0..26 {
        let _ = std::fs::write(format!("{d}\\Note {n:02}.txt"), "bonjour");
    }
    backdrop();
    let what = std::env::args().nth(1).unwrap_or_default();
    let glass = |h: HWND| {
        inject(h);
        order(h, 1, 1);
        pause(1800);
    };
    if what == "coups" {
        return wear(d);
    }
    if what == "menus" {
        return menus(d);
    }
    if what == "facons" {
        return ways();
    }
    if what == "rafale" {
        return burst(d);
    }
    if what == "memoire" {
        return memory(bar);
    }
    if what == "zoom" {
        for (n, step) in [("125", 1), ("150", 2)] {
            println!("agrandi à {n} % : {}", zoom(step));
            pause(3000);
            let h = open(d);
            glass(h);
            point(330, 330, true);
            point(330, 420, false);
            shot(h, &format!("{n}-dossier"));
            unsafe {
                let _ = ShowWindow(h, SW_MAXIMIZE);
            }
            pause(1500);
            photo(&format!("{n}-agrandie"));
            close(h);
        }
        zoom(0);
        return;
    }
    let h = open(d);
    shot(h, "a-de-windows");
    glass(h);
    shot(h, "b-en-verre");
    point(300, 260, true);
    point(330, 316, false);
    shot(h, "c-choisie-et-survol");
    point(945, 46, false);
    shot(h, "d-sur-fermer");
    point(903, 46, false);
    shot(h, "e-sur-agrandir");
    point(140, 380, false);
    point(700, 94, true);
    pause(600);
    shot(h, "f-adresse-ouverte");
    key("esc");
    key("esc");
    unsafe {
        let _ = MoveWindow(h, 20, 20, 700, 480, true);
    }
    pause(900);
    shot(h, "g-plus-petite");
    // Le défilement du volet, tiré à la souris.
    unsafe {
        let _ = MoveWindow(h, 40, 30, 940, 500, true);
    }
    pause(600);
    wheel(140, 380, -3);
    shot(h, "h-volet-defile");
    unsafe {
        let _ = ShowWindow(h, SW_MAXIMIZE);
    }
    pause(1200);
    photo("i-agrandie");
    // Un nouvel onglet : l'accueil.
    chord(0x11, b'T');
    pause(2500);
    photo("j-nouvel-onglet");
    unsafe {
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = MoveWindow(h, 40, 30, 940, 620, true);
    }
    pause(900);
    shot(h, "k-accueil");
    tree(h, 0);
    order(h, 30, 0);
    order(h, 1, 0);
    pause(1500);
    shot(h, "l-rendue");
    order(h, 1, 1);
    pause(1500);
    shot(h, "m-rallumee");
    close(h);
    for (n, w) in [("n-pc", "shell:MyComputerFolder"), ("o-panneau", "shell:ControlPanelFolder"), ("p-corbeille", "shell:RecycleBinFolder")] {
        let k = open(w);
        glass(k);
        shot(k, n);
        close(k);
    }
    println!("explorateur toujours là : {}, {}", folders().len(), pid(bar) != 0 && unsafe { IsWindow(Some(bar)) }.as_bool());
}
/// Allumer et éteindre, encore et encore, en se servant de la fenêtre.
fn wear(d: &str) {
    let h = open(d);
    inject(h);
    for n in 0..14 {
        order(h, 1, 1);
        pause(if n % 3 == 0 { 60 } else { 700 });
        point(300 + 10 * n, 200 + 20 * n, n % 2 == 0);
        point(560, 94, false);
        order(h, 1, 0);
        pause(if n % 4 == 0 { 40 } else { 600 });
        point(140, 300 + 10 * n, false);
        println!("tour {n} : {}", if unsafe { IsWindow(Some(h)) }.as_bool() && door_in(pid(h)).is_some() { "debout" } else { "TOMBÉ" });
    }
    shot(h, "z-apres-les-coups");
}
/// Les menus, les bulles d'aide, et toutes les façons de montrer des fichiers.
fn menus(d: &str) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let slide = |x: i32, y: i32| {
        let (w, h) = screen();
        for k in [30, 20, 10, 4, 0] {
            unsafe { mouse_event(MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE, (x - k) * 65536 / w, y * 65536 / h, 0, 0) };
            pause(30);
        }
    };
    let h = open(d);
    inject(h);
    order(h, 1, 1);
    pause(1800);
    slide(300, 316);
    pause(500);
    shot(h, "a-survol");
    for (n, x) in [("b-nouveau", 100), ("c-trier", 486), ("d-affichage", 576), ("e-plus", 646)] {
        slide(x, 143);
        point(x, 143, true);
        pause(1200);
        photo(n);
        key("esc");
        pause(300);
    }
    slide(410, 94);
    slide(171, 94);
    pause(1600);
    shot(h, "f-bulle");
    slide(300, 260);
    point(300, 260, true);
    unsafe {
        mouse_event(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0, 0);
        mouse_event(MOUSEEVENTF_RIGHTUP, 0, 0, 0, 0);
    }
    pause(2500);
    photo("g-clic-droit");
    key("esc");
    key("esc");
    chord(0x11, b'A');
    pause(700);
    shot(h, "h-tout-choisi");
    close(h);
    let h = open("C:\\Windows\\Web\\Wallpaper\\Windows");
    inject(h);
    order(h, 1, 1);
    pause(1800);
    point(420, 420, true);
    for (n, k) in [("i-tres-grandes", b'1'), ("j-moyennes", b'3'), ("k-tuiles", b'7'), ("l-contenu", b'8')] {
        unsafe {
            keybd_event(0x11, 0, KEYBD_EVENT_FLAGS(0), 0);
            pause(30);
        }
        chord(0x10, k);
        unsafe { keybd_event(0x11, 0, KEYEVENTF_KEYUP, 0) };
        pause(1800);
        slide(330, 260);
        pause(300);
        shot(h, n);
    }
    // Chercher, puis le volet d'aperçu.
    slide(840, 94);
    point(840, 94, true);
    for c in "img".bytes() {
        unsafe {
            keybd_event(c.to_ascii_uppercase(), 0, KEYBD_EVENT_FLAGS(0), 0);
            pause(40);
            keybd_event(c.to_ascii_uppercase(), 0, KEYEVENTF_KEYUP, 0);
        }
    }
    pause(2500);
    shot(h, "m-recherche");
    close(h);
    let h = open(d);
    inject(h);
    order(h, 1, 1);
    pause(1500);
    point(300, 316, true);
    chord(0x12, b'P');
    pause(3000);
    shot(h, "n-apercu");
    chord(0x12, b'P');
    close(h);
    println!("explorateur toujours là : {}", folders().len());
}
fn wheel(x: i32, y: i32, by: i32) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    point(x, y, false);
    unsafe { mouse_event(MOUSEEVENTF_WHEEL, 0, 0, by * 120, 0) };
    pause(600);
}
/// Deux touches ensemble.
fn chord(a: u8, b: u8) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe {
        for (k, f) in [(a, KEYBD_EVENT_FLAGS(0)), (b, KEYBD_EVENT_FLAGS(0)), (b, KEYEVENTF_KEYUP), (a, KEYEVENTF_KEYUP)] {
            keybd_event(k, 0, f, 0);
            pause(40);
        }
    }
}
/// Une touche.
fn key(k: &str) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let k = if k == "f2" { VK_F2 } else { VK_ESCAPE };
    unsafe {
        keybd_event(k.0 as u8, 0, Default::default(), 0);
        pause(40);
        keybd_event(k.0 as u8, 0, KEYEVENTF_KEYUP, 0);
    }
    pause(400);
}
/// Agrandit tout, comme dans les paramètres de Windows : 0 pour 100 %, 1 pour 125 %, 2 pour 150 %.
fn zoom(step: i32) -> bool {
    use windows::Win32::Devices::Display::*;
    #[repr(C)]
    struct Get {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        least: i32,
        now: i32,
        most: i32,
    }
    #[repr(C)]
    struct Set {
        header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
        to: i32,
    }
    unsafe {
        let (mut n, mut m) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut n, &mut m).is_err() {
            return false;
        }
        let (mut paths, mut modes) = (vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize], vec![DISPLAYCONFIG_MODE_INFO::default(); m as usize]);
        if QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut n, paths.as_mut_ptr(), &mut m, modes.as_mut_ptr(), None).is_err() || n == 0 {
            return false;
        }
        let s = paths[0].sourceInfo;
        // Ces deux demandes ne sont pas dans la documentation : ce sont celles des paramètres de Windows.
        let head = |kind, size| DISPLAYCONFIG_DEVICE_INFO_HEADER { r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind), size, adapterId: s.adapterId, id: s.id };
        let mut g = Get { header: head(-3, 32), least: 0, now: 0, most: 0 };
        if DisplayConfigGetDeviceInfo(&mut g.header) != 0 {
            return false;
        }
        let to = Set { header: head(-4, 24), to: g.least + step };
        let ok = DisplayConfigSetDeviceInfo(&to.header) == 0;
        println!("{}", format!("agrandissement de {} à {} : {ok}", g.now - g.least, step));
        pause(3500);
        ok
    }
}

/// Windows + E, encore et encore, pour chaque façon d'écouter : que reste-t-il après chaque fenêtre ?
fn memory(_: HWND) {
    let bar = || unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.unwrap_or_default();
    for name in ["à chaque regard"] {
        let old = pid(bar());
        let _ = std::process::Command::new("taskkill").args(["/F", "/IM", "explorer.exe"]).stdout(std::process::Stdio::null()).status();
        pause(2500);
        if until(6000, || pid(bar()) != 0 && pid(bar()) != old).is_none() {
            let _ = std::process::Command::new("explorer.exe").spawn();
            until(20000, || pid(bar()) != 0);
        }
        pause(6000);
        for _ in 0..3 {
            if describe(front()).contains("StartMenu") || describe(front()).contains("SearchHost") {
                key("esc");
                pause(500);
            }
        }
        point(500, 300, true);
        let p = pid(bar());
        let turn = |n: usize| {
            let mut opened = 0;
            for _ in 0..n {
                let old = folders();
                type_all(&["win+e".to_string()]);
                let mut new = HWND::default();
                until(5000, || {
                    new = folders().into_iter().find(|h| !old.contains(h)).unwrap_or_default();
                    !new.is_invalid()
                });
                if new.is_invalid() {
                    continue;
                }
                opened += 1;
                pause(800);
                unsafe {
                    let _ = PostMessageW(Some(new), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
                until(3000, || !unsafe { IsWindow(Some(new)) }.as_bool());
                pause(200);
            }
            pause(1200);
            (weight(p).0, opened)
        };
        let (a, a2) = (turn(3), turn(8));
        inject(bar());
        order(bar(), 1, 1);
        let (b, c) = (turn(3), turn(8));
        println!("{name} : {} puis {} Mo sans verre, {} puis {} en verre, soit {:.1} puis {:.1} par dossier ({}/8 {}/8)", a.0, a2.0, b.0, c.0, (a2.0 - a.0) as f64 / 8.0, (c.0 - b.0) as f64 / 8.0, a2.1, c.1);
        order(bar(), 1, 0);
        let d = turn(6);
        println!("éteint : {} Mo, soit {:.1} par dossier", d.0, (d.0 - c.0) as f64 / 6.0);
        order(bar(), 1, 1);
    }
}
fn weight(pid: u32) -> (i64, f64) {
    let o = std::process::Command::new("powershell").args(["-NoProfile", "-Command", &format!("$p = Get-Process -Id {pid}; '{{0}} {{1}}' -f [int]($p.PrivateMemorySize64 / 1MB), $p.TotalProcessorTime.TotalSeconds.ToString([cultureinfo]::InvariantCulture)")]).output();
    let t = o.map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string()).unwrap_or_default();
    let mut n = t.split(' ');
    (n.next().and_then(|v| v.parse().ok()).unwrap_or(0), n.next().and_then(|v| v.parse().ok()).unwrap_or(0.0))
}

/// Des dossiers fermés à peine ouverts, à tous les moments possibles.
fn burst(d: &str) {
    let bar = || unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.unwrap_or_default();
    let first = pid(bar());
    // Comme un clic sur la croix, comme Alt + F4, ou en fermant le dernier onglet.
    let way = std::cell::Cell::new(0);
    let shut = |h: HWND| {
        way.set(way.get() + 1);
        note(&format!("--- {}", ["message", "message", "menu", "message"][way.get() % 4].to_string() + if way.get() % 4 == 0 && front() == h { ", ctrl+w" } else { "" }));
        if way.get() % 4 == 0 && front() == h {
            type_all(&["ctrl+w".to_string()]);
        } else if way.get() % 4 == 2 {
            unsafe {
                let _ = PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
            }
        } else {
            unsafe {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
        until(4000, || !unsafe { IsWindow(Some(h)) }.as_bool());
    };
    let fresh = |old: &[HWND]| {
        let mut new = HWND::default();
        until(8000, || {
            new = folders().into_iter().find(|h| !old.contains(h)).unwrap_or_default();
            !new.is_invalid()
        });
        new
    };
    // Chacun dans son programme : à chaque fois, c'est la première fenêtre, celle qu'il faut regarder.
    let mut n = 0;
    for k in 0..26u64 {
        let old = folders();
        let _ = std::process::Command::new("explorer.exe").arg(d).spawn();
        let h = fresh(&old);
        if h.is_invalid() {
            continue;
        }
        n += 1;
        inject(h);
        order(h, 1, 1);
        pause(k * 18);
        shut(h);
    }
    println!("à part : {n} sur 26");
    // Dans l'explorateur de la barre, l'un après l'autre, puis deux à la fois.
    inject(bar());
    order(bar(), 1, 1);
    let mut n = 0;
    for k in 0..22u64 {
        let old = folders();
        type_all(&["win+e".to_string()]);
        let h = fresh(&old);
        if h.is_invalid() {
            continue;
        }
        n += 1;
        pause(k * 22);
        if k % 3 == 2 {
            let old = folders();
            type_all(&["win+e".to_string()]);
            let other = fresh(&old);
            pause(k * 9);
            shut(h);
            if !other.is_invalid() {
                shut(other);
            }
        } else {
            shut(h);
        }
    }
    pause(4000);
    println!("dans la barre : {n} sur 22, explorateur debout : {}", pid(bar()) == first);
}

/// Chaque façon de fermer un dossier : par où passe Windows ?
fn ways() {
    let bar = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.unwrap_or_default();
    inject(bar);
    order(bar, 1, 1);
    for way in ["message", "menu", "ctrl+w", "alt+f4", "croix", "onglet", "ctrl+w aussitôt", "message aussitôt"] {
        for _ in 0..2 {
            let old = folders();
            type_all(&["win+e".to_string()]);
            let mut h = HWND::default();
            until(8000, || {
                h = folders().into_iter().find(|h| !old.contains(h)).unwrap_or_default();
                !h.is_invalid()
            });
            pause(if way.ends_with("aussitôt") { 250 } else { 1800 });
            let mut r = RECT::default();
            let _ = unsafe { GetWindowRect(h, &mut r) };
            note(&format!("--- {way}, devant : {}", front() == h));
            match way.trim_end_matches(" aussitôt") {
                "message" => drop(unsafe { PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)) }),
                "menu" => drop(unsafe { PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0)) }),
                "croix" => type_all(&[format!("clic:{},{}", r.right - 30, r.top + 16)]),
                "onglet" => type_all(&[format!("clic:{},{}", r.left + 237, r.top + 20)]),
                k => type_all(&[k.to_string()]),
            }
            let gone = until(4000, || !unsafe { IsWindow(Some(h)) }.as_bool()).is_some();
            println!("{way} : fermée {gone}");
            if !gone {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                }
            }
            pause(700);
        }
    }
}
/// Dans le même journal que la bibliothèque, pour lire les deux dans l'ordre.
fn note(t: &str) {
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new().append(true).create(true).open("C:\\Users\\Public\\glassdesk-dossiers.txt") {
        let _ = writeln!(f, "{t}");
    }
}

//! Regarde comment ce Windows dessine sa barre et son bureau. Seulement pour les essais.
#![cfg_attr(not(windows), allow(unused))]
#[cfg(windows)]
#[path = "../../src/win/barre.rs"]
mod barre;
#[cfg(windows)]
#[path = "../../src/win/bureau.rs"]
mod bureau;
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
#[cfg(not(windows))]
fn main() {}
#[cfg(windows)]
fn main() {
    if let Err(e) = real::run() {
        println!("ÉCHEC : {e:#}");
        std::process::exit(1);
    }
}
#[cfg(windows)]
mod real {
    use super::{barre, bureau, wide};
    use anyhow::{Context, Result};
    use base64::Engine;
    use std::time::Duration;
    use windows::core::{w, BOOL, PCWSTR};
    use windows::Win32::Foundation::*;
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;
    use windows::Win32::Graphics::Gdi::*;
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Registry::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::*;

    fn wait(ms: u64) {
        // La sonde garde des fenêtres : elle doit répondre à Windows pendant qu'elle attend.
        let until = std::time::Instant::now() + Duration::from_millis(ms);
        while std::time::Instant::now() < until {
            unsafe {
                let mut m = MSG::default();
                while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&m);
                }
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn photo(n: u32, name: &str) {
        unsafe {
            let (cx, cy) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let dc = GetDC(None);
            let mem = CreateCompatibleDC(Some(dc));
            let bmp = CreateCompatibleBitmap(dc, cx, cy);
            let old = SelectObject(mem, bmp.into());
            let _ = BitBlt(mem, 0, 0, cx, cy, Some(dc), 0, 0, SRCCOPY | CAPTUREBLT);
            let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: cx, biHeight: -cy, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let mut px = vec![0u8; (cx * cy * 4) as usize];
            GetDIBits(mem, bmp, 0, cy as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
            SelectObject(mem, old);
            let _ = DeleteObject(bmp.into());
            let _ = DeleteDC(mem);
            ReleaseDC(None, dc);
            let rgb: Vec<u8> = px.chunks(4).flat_map(|p| [p[2], p[1], p[0]]).collect();
            let mut out = vec![];
            let _ = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 82).encode(&rgb, cx as u32, cy as u32, image::ExtendedColorType::Rgb8);
            let mid = ((cy - 12) * cx + 40) as usize * 4;
            println!("photo {n} : {name}, {cx}x{cy}, couleur dans la barre {:?}", &px[mid..mid + 3]);
            for l in base64::engine::general_purpose::STANDARD.encode(out).as_bytes().chunks(3000) {
                println!("PHOTO{n}|{}", std::str::from_utf8(l).unwrap());
            }
        }
    }

    fn class(h: HWND) -> String {
        let mut b = [0u16; 80];
        let n = unsafe { GetClassNameW(h, &mut b) } as usize;
        String::from_utf16_lossy(&b[..n])
    }
    fn tree(h: HWND, depth: usize) {
        unsafe {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            println!("{}{} style {:08x} ex {:08x} [{},{} {}x{}] {}", "  ".repeat(depth), class(h), GetWindowLongPtrW(h, GWL_STYLE) as u32, GetWindowLongPtrW(h, GWL_EXSTYLE) as u32, r.left, r.top, r.right - r.left, r.bottom - r.top, if IsWindowVisible(h).as_bool() { "" } else { "cachée" });
            if depth > 3 {
                return;
            }
            let mut c = GetWindow(h, GW_CHILD).unwrap_or_default();
            while !c.is_invalid() {
                tree(c, depth + 1);
                c = GetWindow(c, GW_HWNDNEXT).unwrap_or_default();
            }
        }
    }
    /// Ce qui est affiché par-dessus le bureau.
    fn above() {
        unsafe extern "system" fn each(h: HWND, _: LPARAM) -> BOOL {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            if IsWindowVisible(h).as_bool() && r.right - r.left > 300 && r.bottom - r.top > 200 {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                println!("au-dessus : {} programme {pid} [{},{} {}x{}]", class(h), r.left, r.top, r.right - r.left, r.bottom - r.top);
            }
            true.into()
        }
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(0));
        }
    }
    fn desktop(title: &str) {
        println!("--- bureau, {title}");
        unsafe extern "system" fn each(h: HWND, _: LPARAM) -> BOOL {
            if ["Progman", "WorkerW", "Shell_TrayWnd"].contains(&class(h).as_str()) {
                tree(h, 0);
            }
            true.into()
        }
        unsafe {
            let _ = EnumWindows(Some(each), LPARAM(0));
        }
    }

    fn build() -> String {
        let read = |n: &str| unsafe {
            let (k, n) = (wide("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"), wide(n));
            let mut b = [0u16; 100];
            let mut len = 200u32;
            let _ = RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut _), Some(&mut len));
            String::from_utf16_lossy(&b[..(len as usize / 2).saturating_sub(1)])
        };
        let mut ubr = 0u32;
        unsafe {
            let (k, n) = (wide("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion"), wide("UBR"));
            let mut len = 4u32;
            let _ = RegGetValueW(HKEY_LOCAL_MACHINE, PCWSTR(k.as_ptr()), PCWSTR(n.as_ptr()), RRF_RT_REG_DWORD, None, Some(&mut ubr as *mut _ as *mut _), Some(&mut len));
        }
        format!("{} {} build {}.{ubr}", read("ProductName"), read("DisplayVersion"), read("CurrentBuildNumber"))
    }

    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        DefWindowProcW(h, m, w, l)
    }

    /// Pose une fenêtre de couleur à la place du fond d'écran.
    fn wallpaper(flip: bool, color: [f32; 4]) -> Result<(HWND, IDXGISwapChain1, ID3D11Device)> {
        unsafe {
            let me = GetModuleHandleW(None)?;
            let c = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: me.into(), lpszClassName: w!("GlassDeskFond"), ..Default::default() };
            RegisterClassW(&c);
            let h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, w!("GlassDeskFond"), w!(""), WS_POPUP, 0, 0, 64, 64, None, None, Some(me.into()), None)?;
            let place = bureau::place()?;
            println!("place : hôte {} icônes {:?}", class(place.host), place.icons.map(class));
            let r = RECT { left: 0, top: 0, right: GetSystemMetrics(SM_CXSCREEN), bottom: GetSystemMetrics(SM_CYSCREEN) };
            bureau::settle(h, place, r)?;
            let (mut d, mut ctx) = (None, None);
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_WARP, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut d), None, Some(&mut ctx))?;
            let (d, ctx) = (d.context("carte")?, ctx.context("carte")?);
            let f: IDXGIFactory2 = CreateDXGIFactory1()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: r.right as u32,
                Height: r.bottom as u32,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: if flip { 2 } else { 1 },
                SwapEffect: if flip { DXGI_SWAP_EFFECT_FLIP_DISCARD } else { DXGI_SWAP_EFFECT_DISCARD },
                ..Default::default()
            };
            let s = f.CreateSwapChainForHwnd(&d, h, &desc, None, None)?;
            for _ in 0..3 {
                let t: ID3D11Texture2D = s.GetBuffer(0)?;
                let mut v = None;
                d.CreateRenderTargetView(&t, None, Some(&mut v))?;
                ctx.ClearRenderTargetView(v.as_ref().context("vue")?, &color);
                s.Present(1, DXGI_PRESENT(0)).ok()?;
                wait(60);
            }
            Ok((h, s, d))
        }
    }

    pub fn run() -> Result<()> {
        unsafe {
            let _ = windows::Win32::UI::HiDpi::SetProcessDpiAwarenessContext(windows::Win32::UI::HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        println!("Windows : {}", build());
        println!("explorateur : {:?}", barre::explorer());
        // Les fenêtres ouvertes sont écartées, pour voir le bureau.
        unsafe {
            let key = |k: VIRTUAL_KEY, up: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: k, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, ..Default::default() } } };
            SendInput(&[key(VK_LWIN, false), key(VK_D, false), key(VK_D, true), key(VK_LWIN, true)], std::mem::size_of::<INPUT>() as i32);
        }
        wait(1500);
        above();
        desktop("avant");
        photo(1, "tel quel");
        let blt = wallpaper(false, [0.05, 0.55, 0.35, 1.0]);
        match &blt {
            Ok(_) => println!("fond posé (copie)"),
            Err(e) => println!("ÉCHEC fond (copie) : {e:#}"),
        }
        wait(800);
        desktop("fond posé");
        photo(2, "fond posé, par copie");
        let flip = wallpaper(true, [0.55, 0.10, 0.45, 1.0]);
        match &flip {
            Ok(_) => println!("fond posé (échange)"),
            Err(e) => println!("ÉCHEC fond (échange) : {e:#}"),
        }
        wait(800);
        photo(3, "fond posé, par échange");
        let dll = std::env::args().nth(1).context("chemin de la bibliothèque")?;
        println!("chargement : {:?}", barre::load(std::path::Path::new(&dll), 1, 0));
        wait(3000);
        println!("chargée : {}", barre::is_loaded());
        photo(4, "barre transparente");
        println!("verre : {}", barre::set(2, 60));
        wait(700);
        photo(5, "barre en verre");
        println!("voile : {}", barre::set(1, 128));
        wait(500);
        photo(6, "barre voilée");
        println!("normale : {}", barre::set(0, 0));
        wait(500);
        photo(7, "barre normale");
        barre::set(1, 0);
        wait(300);
        Ok(())
    }
}

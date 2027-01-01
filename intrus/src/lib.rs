//! Entre dans l'explorateur et note tout : qui peint quoi, et de quoi sont faits les morceaux WinUI.
#![cfg(windows)]
#![allow(static_mut_refs, clippy::missing_safety_doc)]
#[allow(warnings)]
mod liens {
    include!(concat!(env!("OUT_DIR"), "/liens.rs"));
}
#[allow(warnings)]
mod winui;
use liens::*;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::ffi::c_void;
use std::io::Write;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::Mutex;
use windows_core::{implement, w, IInspectable, IUnknown, Interface, Ref, Result, BOOL, GUID, HRESULT, PCSTR, PCWSTR};

const LOG: &str = "C:\\Users\\Public\\sonde.txt";
const ID: GUID = GUID::from_u128(0x6d3f1a52_9c0e_4b7e_a1d4_5b0c7e2f8a77);
/// 0 : noter seulement. 1 : les fonds sombres deviennent transparents.
static MODE: AtomicU32 = AtomicU32::new(0);

fn say(t: &str) {
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(LOG) {
        let _ = f.write_all(format!("{t}\r\n").as_bytes());
    }
}

// ---------------- Qui peint quoi ----------------

static SEEN: Mutex<BTreeMap<String, (u32, String)>> = Mutex::new(BTreeMap::new());
thread_local! {
    static PAINTING: RefCell<Vec<(isize, String)>> = RefCell::default();
    static IN: Cell<bool> = const { Cell::new(false) };
}
fn class(h: HWND) -> String {
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn module_of(at: *const c_void) -> String {
    unsafe {
        let mut m = HMODULE::default();
        if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, PCWSTR(at as *const u16), &mut m).is_err() {
            return "?".into();
        }
        let mut b = [0u16; 260];
        let n = GetModuleFileNameW(Some(m), &mut b);
        String::from_utf16_lossy(&b[..n as usize]).rsplit('\\').next().unwrap_or("?").to_lowercase()
    }
}
fn callers() -> String {
    let mut a = [std::ptr::null_mut::<c_void>(); 9];
    let n = unsafe { RtlCaptureStackBackTrace(1, &mut a, None) };
    let mut v: Vec<String> = a[..n as usize].iter().map(|a| module_of(*a)).filter(|m| !m.starts_with("intrus")).collect();
    v.dedup();
    v.truncate(3);
    v.join("<")
}
fn note(what: &str, dc: HDC, detail: String, sample: impl FnOnce() -> String) {
    if IN.replace(true) {
        return;
    }
    let w = unsafe { WindowFromDC(dc) };
    let on = if w.0.is_null() { PAINTING.with(|p| p.borrow().last().map(|p| format!("mem/{}", p.1)).unwrap_or("mem/-".into())) } else { class(w) };
    let key = format!("{on} | {what} | {detail} | {}", callers());
    if let Ok(mut s) = SEEN.lock() {
        let n = s.len();
        if let Some(e) = s.get_mut(&key) {
            e.0 += 1;
        } else if n < 3000 {
            s.insert(key, (1, sample()));
        }
    }
    IN.set(false);
}
fn flush(title: &str) {
    let all = std::mem::take(&mut *SEEN.lock().unwrap());
    say(&format!("==== {title} : {} façons de peindre", all.len()));
    for (k, (n, s)) in all {
        say(&format!("{k} | {n}x | {s}"));
    }
}
fn rc(r: *const RECT) -> String {
    if r.is_null() {
        return "-".into();
    }
    let r = unsafe { *r };
    format!("{}x{} en {},{}", r.right - r.left, r.bottom - r.top, r.left, r.top)
}
fn brush(b: HBRUSH) -> String {
    let n = b.0 as usize;
    if n <= 31 {
        return format!("sys{}", n as i32 - 1);
    }
    let mut l = LOGBRUSH::default();
    unsafe { GetObjectW(HGDIOBJ(b.0), std::mem::size_of::<LOGBRUSH>() as i32, Some(&mut l as *mut _ as *mut _)) };
    format!("style{} {:06x}", l.lbStyle.0, l.lbColor.0)
}
fn theme(t: HTHEME) -> String {
    type F = unsafe extern "system" fn(HTHEME, *mut u16, i32) -> HRESULT;
    static F0: std::sync::OnceLock<Option<usize>> = std::sync::OnceLock::new();
    let f = F0.get_or_init(|| unsafe { GetProcAddress(GetModuleHandleW(w!("uxtheme.dll")).ok()?, PCSTR(74 as *const u8)) }.map(|f| f as usize));
    let Some(f) = f else { return "?".into() };
    let mut b = [0u16; 128];
    let f: F = unsafe { std::mem::transmute(*f) };
    let r = unsafe { f(t, b.as_mut_ptr(), 128) };
    if r.is_err() { format!("{:x}", r.0) } else { String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(0)]) }
}
fn is_dark(b: HBRUSH) -> bool {
    if b.0 as usize <= 31 {
        return false;
    }
    let mut l = LOGBRUSH::default();
    unsafe { GetObjectW(HGDIOBJ(b.0), std::mem::size_of::<LOGBRUSH>() as i32, Some(&mut l as *mut _ as *mut _)) };
    let c = l.lbColor.0;
    let (r, g, b) = (c & 255, c >> 8 & 255, c >> 16 & 255);
    l.lbStyle.0 == 0 && r == g && g == b && r < 0x40
}
/// Cette peinture est-elle pour une fenêtre de dossier ?
fn folder(dc: HDC) -> bool {
    let w = unsafe { WindowFromDC(dc) };
    let w = if w.0.is_null() { PAINTING.with(|p| p.borrow().last().map(|p| HWND(p.0 as *mut _)).unwrap_or_default()) } else { w };
    !w.0.is_null() && class(unsafe { GetAncestor(w, GA_ROOT) }) == "CabinetWClass"
}

unsafe extern "system" fn my_begin(h: HWND, p: *mut PAINTSTRUCT) -> HDC {
    PAINTING.with(|v| v.borrow_mut().push((h.0 as isize, class(h))));
    BeginPaint(h, p)
}
unsafe extern "system" fn my_end(h: HWND, p: *const PAINTSTRUCT) -> BOOL {
    PAINTING.with(|v| v.borrow_mut().pop());
    EndPaint(h, p)
}
unsafe extern "system" fn my_fill(dc: HDC, r: *const RECT, b: HBRUSH) -> i32 {
    note("FillRect", dc, brush(b), || rc(r));
    if MODE.load(SeqCst) & 1 != 0 && is_dark(b) && folder(dc) {
        let q = *r;
        return PatBlt(dc, q.left, q.top, q.right - q.left, q.bottom - q.top, BLACKNESS).as_bool() as i32;
    }
    FillRect(dc, r, b)
}
unsafe extern "system" fn my_pat(dc: HDC, x: i32, y: i32, w: i32, h: i32, rop: ROP_CODE) -> BOOL {
    note("PatBlt", dc, format!("rop{:x}", rop.0), || format!("{w}x{h} en {x},{y}"));
    PatBlt(dc, x, y, w, h, rop)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn my_bit(dc: HDC, x: i32, y: i32, w: i32, h: i32, from: HDC, a: i32, b: i32, rop: ROP_CODE) -> BOOL {
    note("BitBlt", dc, format!("rop{:x}", rop.0), || format!("{w}x{h} en {x},{y}"));
    BitBlt(dc, x, y, w, h, Some(from), a, b, rop).is_ok().into()
}
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn my_out(dc: HDC, x: i32, y: i32, o: u32, r: *const RECT, t: PCWSTR, n: u32, dx: *const i32) -> BOOL {
    note("ExtTextOutW", dc, format!("options{o:x} fond{:06x} {}", GetBkColor(dc).0, if n == 0 { "vide" } else { "texte" }), || rc(r));
    type F = unsafe extern "system" fn(HDC, i32, i32, u32, *const RECT, PCWSTR, u32, *const i32) -> BOOL;
    real::<F>(5)(dc, x, y, o, r, t, n, dx)
}
unsafe extern "system" fn my_theme(t: HTHEME, dc: HDC, part: i32, state: i32, r: *const RECT, clip: *const RECT) -> HRESULT {
    note("DrawThemeBackground", dc, format!("{} {part}/{state}", theme(t)), || rc(r));
    type F = unsafe extern "system" fn(HTHEME, HDC, i32, i32, *const RECT, *const RECT) -> HRESULT;
    real::<F>(6)(t, dc, part, state, r, clip)
}
unsafe extern "system" fn my_theme_ex(t: HTHEME, dc: HDC, part: i32, state: i32, r: *const RECT, o: *const c_void) -> HRESULT {
    note("DrawThemeBackgroundEx", dc, format!("{} {part}/{state}", theme(t)), || rc(r));
    type F = unsafe extern "system" fn(HTHEME, HDC, i32, i32, *const RECT, *const c_void) -> HRESULT;
    real::<F>(7)(t, dc, part, state, r, o)
}
unsafe extern "system" fn my_color(t: HTHEME, part: i32, state: i32, prop: i32, out: *mut u32) -> HRESULT {
    type F = unsafe extern "system" fn(HTHEME, i32, i32, i32, *mut u32) -> HRESULT;
    let r = real::<F>(8)(t, part, state, prop, out);
    note("GetThemeColor", HDC::default(), format!("{} {part}/{state} prop{prop} = {:06x}", theme(t), if r.is_ok() { *out } else { 0xffffffff }), String::new);
    r
}
unsafe extern "system" fn my_parent(h: HWND, dc: HDC, r: *const RECT) -> HRESULT {
    note("DrawThemeParentBackground", dc, class(h), || rc(r));
    type F = unsafe extern "system" fn(HWND, HDC, *const RECT) -> HRESULT;
    real::<F>(9)(h, dc, r)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn my_text(t: HTHEME, dc: HDC, part: i32, state: i32, s: PCWSTR, n: i32, f: u32, r: *mut RECT, o: *const c_void) -> HRESULT {
    note("DrawThemeTextEx", dc, format!("{} {part}/{state} options {:x}", theme(t), if o.is_null() { 0 } else { *(o as *const u32).add(1) }), || rc(r));
    type F = unsafe extern "system" fn(HTHEME, HDC, i32, i32, PCWSTR, i32, u32, *mut RECT, *const c_void) -> HRESULT;
    real::<F>(10)(t, dc, part, state, s, n, f, r, o)
}
unsafe extern "system" fn my_buffer(dc: HDC, r: *const RECT, f: i32, p: *const c_void, out: *mut HDC) -> isize {
    note("BeginBufferedPaint", dc, format!("format {f} options {:x}", if p.is_null() { 0 } else { *(p as *const u32).add(1) }), || rc(r));
    type F = unsafe extern "system" fn(HDC, *const RECT, i32, *const c_void, *mut HDC) -> isize;
    real::<F>(11)(dc, r, f, p, out)
}
unsafe extern "system" fn my_sys(n: i32) -> HBRUSH {
    note("GetSysColorBrush", HDC::default(), format!("{n}"), String::new);
    type F = unsafe extern "system" fn(i32) -> HBRUSH;
    real::<F>(12)(n)
}
unsafe extern "system" fn my_bk(dc: HDC, c: u32) -> u32 {
    type F = unsafe extern "system" fn(HDC, u32) -> u32;
    real::<F>(13)(dc, c)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn my_alpha(dc: HDC, x: i32, y: i32, w: i32, h: i32, from: HDC, a: i32, b: i32, c: i32, d: i32, f: u32) -> BOOL {
    note("AlphaBlend", dc, format!("{f:08x}"), || format!("{w}x{h} en {x},{y}"));
    type F = unsafe extern "system" fn(HDC, i32, i32, i32, i32, HDC, i32, i32, i32, i32, u32) -> BOOL;
    real::<F>(14)(dc, x, y, w, h, from, a, b, c, d, f)
}
unsafe extern "system" fn my_solid(c: u32) -> HBRUSH {
    type F = unsafe extern "system" fn(u32) -> HBRUSH;
    real::<F>(15)(c)
}
/// Le nom, où la trouver, et la nôtre.
fn hooks() -> [(&'static str, &'static str, usize); 16] {
    [
        ("BeginPaint", "user32.dll", my_begin as *const () as usize),
        ("EndPaint", "user32.dll", my_end as *const () as usize),
        ("FillRect", "user32.dll", my_fill as *const () as usize),
        ("PatBlt", "gdi32.dll", my_pat as *const () as usize),
        ("BitBlt", "gdi32.dll", my_bit as *const () as usize),
        ("ExtTextOutW", "gdi32.dll", my_out as *const () as usize),
        ("DrawThemeBackground", "uxtheme.dll", my_theme as *const () as usize),
        ("DrawThemeBackgroundEx", "uxtheme.dll", my_theme_ex as *const () as usize),
        ("GetThemeColor", "uxtheme.dll", my_color as *const () as usize),
        ("DrawThemeParentBackground", "uxtheme.dll", my_parent as *const () as usize),
        ("DrawThemeTextEx", "uxtheme.dll", my_text as *const () as usize),
        ("BeginBufferedPaint", "uxtheme.dll", my_buffer as *const () as usize),
        ("GetSysColorBrush", "user32.dll", my_sys as *const () as usize),
        ("SetBkColor", "gdi32.dll", my_bk as *const () as usize),
        ("GdiAlphaBlend", "gdi32.dll", my_alpha as *const () as usize),
        ("CreateSolidBrush", "gdi32.dll", my_solid as *const () as usize),
    ]
}
static REAL: std::sync::OnceLock<[usize; 16]> = std::sync::OnceLock::new();
unsafe fn real<F: Copy>(n: usize) -> F {
    let a = REAL.get_or_init(|| hooks().map(|(name, dll, _)| {
        let (d, n): (Vec<u16>, Vec<u8>) = (dll.encode_utf16().chain([0]).collect(), name.bytes().chain([0]).collect());
        GetModuleHandleW(PCWSTR(d.as_ptr())).ok().and_then(|m| GetProcAddress(m, PCSTR(n.as_ptr()))).map_or(0, |f| f as usize)
    }));
    std::mem::transmute_copy(&a[n])
}

unsafe fn at<T: Copy>(base: usize, rva: u32) -> T {
    std::ptr::read_unaligned((base + rva as usize) as *const T)
}
unsafe fn text_at(base: usize, rva: u32) -> String {
    std::ffi::CStr::from_ptr((base + rva as usize) as *const _).to_string_lossy().to_string()
}
unsafe fn patch(base: usize) -> Vec<String> {
    let mut done = vec![];
    let nt = at::<u32>(base, 0x3c);
    let dir = |n: u32| at::<u32>(base, nt + 24 + 112 + n * 8);
    let all = hooks();
    let mut table = |dll: String, names: u32, slots: u32, how: &str| {
        let mut i = 0;
        loop {
            let n = at::<u64>(base, names + i * 8);
            if n == 0 {
                break;
            }
            {
                let found = if n >> 63 == 0 {
                    let name = std::ffi::CStr::from_ptr((base + n as usize + 2) as *const _).to_bytes();
                    all.iter().find(|h| h.0.as_bytes() == name)
                } else if dll.eq_ignore_ascii_case("uxtheme.dll") {
                    let f = GetModuleHandleW(w!("uxtheme.dll")).ok().and_then(|m| GetProcAddress(m, PCSTR((n & 0xffff) as *const u8))).map_or(0, |f| f as usize);
                    let i = (0..all.len()).find(|i| f != 0 && real::<usize>(*i) == f);
                    if i.is_none() {
                        done.push(format!("n°{}", n & 0xffff));
                    }
                    i.map(|i| &all[i])
                } else {
                    None
                };
                if let Some(h) = found {
                    let slot = (base + slots as usize + i as usize * 8) as *mut usize;
                    let mut old = PAGE_PROTECTION_FLAGS(0);
                    if VirtualProtect(slot as *const _, 8, PAGE_READWRITE, &mut old).is_ok() {
                        slot.write_volatile(h.2);
                        let mut o = PAGE_PROTECTION_FLAGS(0);
                        let _ = VirtualProtect(slot as *const _, 8, old, &mut o);
                        done.push(format!("{how}{}", h.0));
                    } else {
                        done.push(format!("REFUS {}", h.0));
                    }
                }
            }
            i += 1;
        }
    };
    let mut d = dir(1);
    while d != 0 && at::<u32>(base, d + 16) != 0 {
        let (names, slots) = (at::<u32>(base, d), at::<u32>(base, d + 16));
        if names != 0 {
            table(text_at(base, at::<u32>(base, d + 12)), names, slots, "");
        }
        d += 20;
    }
    let mut d = dir(13);
    while d != 0 && at::<u32>(base, d + 4) != 0 {
        table(text_at(base, at::<u32>(base, d + 4)), at::<u32>(base, d + 16), at::<u32>(base, d + 12), "~");
        d += 32;
    }
    done
}
fn patch_all() {
    unsafe {
        let _: F0 = real::<F0>(0);
        let (mut m, mut n) = ([HMODULE::default(); 1024], 0u32);
        let _ = K32EnumProcessModules(GetCurrentProcess(), m.as_mut_ptr(), 8192, &mut n);
        for h in &m[..(n as usize / 8).min(1024)] {
            let mut b = [0u16; 260];
            let k = GetModuleFileNameW(Some(*h), &mut b);
            let path = String::from_utf16_lossy(&b[..k as usize]);
            let name = path.rsplit('\\').next().unwrap_or("").to_lowercase();
            if false && name.contains("xaml") || name.contains("udk") || name.contains("microsoft.ui") || name.contains("fileexp") || name.contains("explorer") || name.contains("winui") {
                say(&format!("module {path}"));
            }
            if ["explorerframe.dll", "shell32.dll", "dui70.dll", "comctl32.dll", "uxtheme.dll", "duser.dll", "windows.storage.dll", "explorer.exe", "shlwapi.dll", "propsys.dll", "windows.ui.fileexplorer.dll", "fileexplorerextensions.dll", "user32.dll", "thumbcache.dll", "structuredquery.dll", "shcore.dll"].contains(&name.as_str()) {
                say(&format!("accroché {name} : {}", patch(h.0 as usize).join(" ")));
            }
        }
    }
}
type F0 = unsafe extern "system" fn();

// ---------------- Entrée ----------------

static STARTED: AtomicBool = AtomicBool::new(false);
#[no_mangle]
pub unsafe extern "system" fn entrer(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if !STARTED.swap(true, SeqCst) {
        me();
        say(&format!("##### entré dans le programme {}, fil {}", GetCurrentProcessId(), GetCurrentThreadId()));
        std::thread::spawn(|| unsafe { open_door() });
    }
    CallNextHookEx(None, code, w, l)
}
fn me() -> HINSTANCE {
    let mut m = HMODULE::default();
    unsafe {
        let _ = GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_PIN, PCWSTR(me as *const () as *const u16), &mut m);
    }
    HINSTANCE(m.0)
}
#[repr(C)]
struct Msg([usize; 8]);
windows_core::link!("user32.dll" "system" fn GetMessageW(m: *mut Msg, h: HWND, a: u32, b: u32) -> i32);
windows_core::link!("user32.dll" "system" fn DispatchMessageW(m: *const Msg) -> isize);
/// Un fil à nous, qui reçoit les ordres de la sonde.
unsafe fn open_door() {
    let class = WNDCLASSW { lpfnWndProc: Some(on_order), hInstance: me(), lpszClassName: w!("SondePorte"), ..Default::default() };
    RegisterClassW(&class);
    let _ = CreateWindowExW(WINDOW_EX_STYLE(0), w!("SondePorte"), PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(me()), None);
    let mut m = Msg([0; 8]);
    while GetMessageW(&mut m, HWND::default(), 0, 0) > 0 {
        DispatchMessageW(&m);
    }
}
unsafe extern "system" fn on_order(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        m if m == WM_APP + 1 => patch_all(),
        m if m == WM_APP + 2 => flush(&format!("relevé {}", wp.0)),
        m if m == WM_APP + 3 => MODE.store(wp.0 as u32, SeqCst),
        m if m == WM_APP + 4 => diag(),
        m if m == WM_APP + 5 => {
            WANT.store(true, SeqCst);
            for t in THREADS.lock().unwrap().iter() {
                let _ = PostMessageW(HWND(*t as *mut _), WM_APP + 1, 0, 0);
            }
        }
        _ => return DefWindowProcW(h, msg, wp, lp),
    }
    LRESULT(1)
}
windows_core::link!("user32.dll" "system" fn PostMessageW(h: HWND, m: u32, w: usize, l: isize) -> i32);

// ---------------- Les morceaux WinUI ----------------

static WANT: AtomicBool = AtomicBool::new(false);
static THREADS: Mutex<Vec<isize>> = Mutex::new(vec![]);
fn diag() {
    unsafe {
        type Attach = unsafe extern "system" fn(PCWSTR, u32, PCWSTR, PCWSTR, GUID, PCWSTR) -> HRESULT;
        let mut b = [0u16; 260];
        GetModuleFileNameW(Some(HMODULE(me().0)), &mut b);
        for dll in [w!("Microsoft.Internal.FrameworkUdk.dll"), w!("Microsoft.UI.Xaml.dll")] {
            let Ok(m) = GetModuleHandleW(dll) else {
                say(&format!("{} absent", dll.to_string().unwrap()));
                continue;
            };
            let Some(f) = GetProcAddress(m, PCSTR(c"InitializeXamlDiagnosticsEx".as_ptr() as *const u8)) else {
                say(&format!("{} ne propose pas le diagnostic", dll.to_string().unwrap()));
                continue;
            };
            let f: Attach = std::mem::transmute(f);
            for prefix in ["WinUIVisualDiagConnection", "VisualDiagConnection"] {
                for i in 1..200 {
                    let name: Vec<u16> = format!("{prefix}{i}").encode_utf16().chain([0]).collect();
                    let r = f(PCWSTR(name.as_ptr()), GetCurrentProcessId(), PCWSTR::null(), PCWSTR(b.as_ptr()), ID, PCWSTR::null());
                    if r.0 as u32 != 0x80070490 {
                        say(&format!("{} {prefix}{i} : {:#010x}", dll.to_string().unwrap(), r.0));
                        if r.is_ok() {
                            return;
                        }
                        break;
                    }
                }
            }
        }
        say("aucun branchement WinUI");
    }
}
struct Here {
    window: HWND,
    some: BTreeMap<u64, winui::DependencyObject>,
}
thread_local!(static HERE: RefCell<Option<std::mem::ManuallyDrop<Here>>> = const { RefCell::new(None) });
unsafe extern "system" fn on_xaml(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if msg == WM_APP + 1 {
        let _ = std::panic::catch_unwind(dump);
        return LRESULT(1);
    }
    DefWindowProcW(h, msg, wp, lp)
}
#[implement(IVisualTreeServiceCallback2)]
struct Watcher {
    tools: IXamlDiagnostics,
}
impl IVisualTreeServiceCallback_Impl for Watcher_Impl {
    fn OnVisualTreeChange(&self, _: &ParentChildRelation, e: &VisualElement, how: VisualMutationType) -> Result<()> {
        HERE.with(|h| {
            let mut h = h.borrow_mut();
            let h = h.get_or_insert_with(|| {
                let window = unsafe {
                    let class = WNDCLASSW { lpfnWndProc: Some(on_xaml), hInstance: me(), lpszClassName: w!("SondeXaml"), ..Default::default() };
                    RegisterClassW(&class);
                    CreateWindowExW(WINDOW_EX_STYLE(0), w!("SondeXaml"), PCWSTR::null(), WINDOW_STYLE(0), 0, 0, 0, 0, Some(HWND_MESSAGE), None, Some(me()), None).unwrap_or_default()
                };
                THREADS.lock().unwrap().push(window.0 as isize);
                say(&format!("premier morceau WinUI sur le fil {} : {} #{}", unsafe { GetCurrentThreadId() }, *e.Type, *e.Name));
                std::mem::ManuallyDrop::new(Here { window, some: BTreeMap::new() })
            });
            let _ = h.window;
            if how == Remove {
                h.some.remove(&e.Handle);
            } else if let Ok(d) = unsafe { self.tools.GetIInspectableFromHandle(e.Handle) }.and_then(|i: IInspectable| i.cast()) {
                h.some.insert(e.Handle, d);
            }
        });
        Ok(())
    }
}
impl IVisualTreeServiceCallback2_Impl for Watcher_Impl {
    fn OnElementStateChanged(&self, _: u64, _: VisualElementState, _: &PCWSTR) -> Result<()> {
        Ok(())
    }
}
fn dump() {
    use winui::*;
    let all: Vec<DependencyObject> = HERE.with(|h| h.borrow().as_ref().map(|h| h.some.values().cloned().collect()).unwrap_or_default());
    let mut tops: Vec<DependencyObject> = vec![];
    for d in &all {
        if d.cast::<UIElement>().is_err() {
            continue;
        }
        let mut at = d.clone();
        while let Ok(up) = VisualTreeHelper::GetParent(&at) {
            at = up;
        }
        if !tops.contains(&at) {
            tops.push(at);
        }
    }
    let mut t = format!("=== WinUI, fil {} : {} morceaux, {} racines\r\n", unsafe { GetCurrentThreadId() }, all.len(), tops.len());
    for d in &tops {
        if let Ok(u) = d.cast::<UIElement>() {
            tree(d, &u, 0, &mut t);
        }
    }
    say(&t);
}
fn name_of(i: &impl Interface) -> String {
    i.cast::<IInspectable>().and_then(|i| i.GetRuntimeClassName()).map(|n| n.to_string()).unwrap_or_default()
}
fn paint(b: Result<winui::Brush>) -> String {
    use winui::*;
    let Ok(b) = b else { return "-".into() };
    let c = |c: Result<Color>| c.map(|c| format!("{:02x}{:02x}{:02x}{:02x}", c.A, c.R, c.G, c.B)).unwrap_or_default();
    let mut t = name_of(&b).rsplit('.').next().unwrap_or_default().to_string();
    if let Ok(s) = b.cast::<SolidColorBrush>() {
        t = c(s.Color());
    }
    if let Ok(a) = b.cast::<AcrylicBrush>() {
        t += &format!("({} à {:.2}, secours {})", c(a.TintColor()), a.TintOpacity().unwrap_or(0.0), c(a.FallbackColor()));
    }
    let o = b.Opacity().unwrap_or(1.0);
    if o != 1.0 {
        t += &format!(" à {o:.2}");
    }
    t
}
fn tree(e: &winui::DependencyObject, root: &winui::UIElement, depth: usize, out: &mut String) {
    use winui::*;
    let kind = name_of(e);
    let mut l = format!("{}{}", " ".repeat(depth), kind.strip_prefix("Microsoft.UI.Xaml.").unwrap_or(&kind));
    if let Ok(f) = e.cast::<FrameworkElement>() {
        let name = f.Name().map(|n| n.to_string()).unwrap_or_default();
        if !name.is_empty() {
            l += &format!("#{name}");
        }
        let at = f.TransformToVisual(root).and_then(|t| t.TransformPoint(Point { X: 0.0, Y: 0.0 })).unwrap_or_default();
        l += &format!(" {:.0}x{:.0} en {:.0},{:.0} thème {}", f.ActualWidth().unwrap_or(0.0), f.ActualHeight().unwrap_or(0.0), at.X, at.Y, f.ActualTheme().map(|t| t.0).unwrap_or(-1));
    }
    if let Ok(u) = e.cast::<UIElement>() {
        if u.Visibility().is_ok_and(|v| v != Visibility::Visible) {
            l += " CACHÉ";
        }
        let o = u.Opacity().unwrap_or(1.0);
        if o != 1.0 {
            l += &format!(" opacité {o:.2}");
        }
    }
    let round = |r: Result<CornerRadius>| r.map(|r| if r.TopLeft + r.BottomRight > 0.0 { format!(" coins {},{},{},{}", r.TopLeft, r.TopRight, r.BottomRight, r.BottomLeft) } else { String::new() }).unwrap_or_default();
    if let Ok(b) = e.cast::<Border>() {
        l += &format!(" fond {} bord {} {}{}", paint(b.Background()), paint(b.BorderBrush()), b.BorderThickness().map(|t| t.Left).unwrap_or(0.0), round(b.CornerRadius()));
    } else if let Ok(p) = e.cast::<Panel>() {
        l += &format!(" fond {}", paint(p.Background()));
        if let Ok(g) = e.cast::<Grid>() {
            l += &format!(" bord {} {}{}", paint(g.BorderBrush()), g.BorderThickness().map(|t| t.Left).unwrap_or(0.0), round(g.CornerRadius()));
        }
    } else if let Ok(c) = e.cast::<Control>() {
        l += &format!(" fond {} bord {} {}", paint(c.Background()), paint(c.BorderBrush()), c.BorderThickness().map(|t| t.Left).unwrap_or(0.0));
    } else if let Ok(c) = e.cast::<ContentPresenter>() {
        l += &format!(" fond {}{}", paint(c.Background()), round(c.CornerRadius()));
    } else if let Ok(s) = e.cast::<Shape>() {
        l += &format!(" couleur {} trait {}", paint(s.Fill()), paint(s.Stroke()));
    } else if let Ok(t) = e.cast::<TextBlock>() {
        l += &format!(" « {} » {}", t.Text().map(|t| t.to_string().chars().take(30).collect::<String>()).unwrap_or_default(), paint(t.Foreground()));
    }
    *out += &l;
    *out += "\r\n";
    for i in 0..VisualTreeHelper::GetChildrenCount(e).unwrap_or(0) {
        if let Ok(c) = VisualTreeHelper::GetChild(e, i) {
            tree(&c, root, depth + 1, out);
        }
    }
}

struct Shared<T>(T);
unsafe impl<T> Send for Shared<T> {}
#[implement(IObjectWithSite)]
struct Entry;
impl IObjectWithSite_Impl for Entry_Impl {
    fn SetSite(&self, site: Ref<IUnknown>) -> Result<()> {
        let Some(site) = site.as_ref() else { return Ok(()) };
        let all = Shared((site.cast::<IVisualTreeService3>()?, site.cast::<IXamlDiagnostics>()?));
        say("la porte WinUI s'ouvre");
        std::thread::spawn(move || {
            let all = all;
            let (service, tools) = all.0;
            let w: IVisualTreeServiceCallback2 = Watcher { tools }.into();
            let r = w.cast::<IVisualTreeServiceCallback>().and_then(|w| unsafe { service.AdviseVisualTreeChange(&w) });
            say(&format!("à l'écoute de WinUI : {r:?}"));
            std::mem::forget((service, w));
        });
        Ok(())
    }
    fn GetSite(&self, _: *const GUID, _: *mut *mut c_void) -> Result<()> {
        Err(HRESULT(0x80004001u32 as i32).into())
    }
}
#[implement(IClassFactory)]
struct Factory;
impl IClassFactory_Impl for Factory_Impl {
    fn CreateInstance(&self, _: Ref<IUnknown>, iid: *const GUID, out: *mut *mut c_void) -> Result<()> {
        let e: IObjectWithSite = Entry.into();
        unsafe { e.query(iid, out) }.ok()
    }
    fn LockServer(&self, _: BOOL) -> Result<()> {
        Ok(())
    }
}
#[no_mangle]
pub unsafe extern "system" fn DllGetClassObject(class: *const GUID, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
    if *class != ID {
        return CLASS_E_CLASSNOTAVAILABLE;
    }
    let f: IClassFactory = Factory.into();
    f.query(iid, out)
}
#[no_mangle]
pub extern "system" fn DllCanUnloadNow() -> HRESULT {
    HRESULT(1)
}

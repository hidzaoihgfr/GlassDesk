//! Les fenêtres ouvertes, comme les range l'Alt + Tab de Windows : lesquelles, leur nom, leur icône, et comment y aller.
use super::{applis, text, wide};
use eframe::egui::{vec2, Color32, ColorImage, Vec2};
use windows::core::{w, BOOL, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::{OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION};
use windows::Win32::UI::Shell::PropertiesSystem::{IPropertyStore, SHGetPropertyStoreForWindow};
use windows::Win32::UI::Shell::{IShellItem, SHCreateItemFromParsingName};
use windows::Win32::UI::WindowsAndMessaging::*;

fn style(h: HWND) -> WINDOW_EX_STYLE {
    WINDOW_EX_STYLE(unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32)
}
fn class(h: HWND) -> String {
    let mut b = [0u16; 128];
    unsafe { GetClassNameW(h, &mut b) };
    text(&b)
}
/// Une application en pause, ou d'un autre bureau de Windows, est là sans se voir.
fn is_cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    unsafe { DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut _ as *mut _, 4) }.is_ok() && v != 0
}
/// Une vraie fenêtre d'application : elle se voit, et ce n'est ni un outil, ni un calque posé sur les autres.
fn counts(h: HWND) -> bool {
    let s = style(h);
    unsafe {
        if !IsWindowVisible(h).as_bool() || s.contains(WS_EX_TOOLWINDOW) || s.contains(WS_EX_NOACTIVATE) && !s.contains(WS_EX_APPWINDOW) || s.contains(WS_EX_LAYERED | WS_EX_TRANSPARENT) && !s.contains(WS_EX_APPWINDOW) {
            return false;
        }
        let mut r = RECT::default();
        let sized = IsIconic(h).as_bool() || GetWindowRect(h, &mut r).is_ok() && r.right > r.left && r.bottom > r.top;
        // Sans titre, ou retirée de la barre des tâches par son application : Windows ne la montre pas non plus.
        sized && GetWindowTextLengthW(h) > 0 && GetPropW(h, w!("ITaskList_Deleted")).is_invalid() && !is_cloaked(h) && class(h) != "Windows.UI.Core.CoreWindow"
    }
}
/// La dernière utilisée, parmi une fenêtre et ses boîtes de dialogue.
fn last_used(h: HWND) -> HWND {
    let mut w = h;
    for _ in 0..16 {
        let next = unsafe { GetLastActivePopup(w) };
        if next == w || next.is_invalid() || unsafe { IsWindowVisible(next) }.as_bool() {
            return if next.is_invalid() { w } else { next };
        }
        w = next;
    }
    w
}

/// Celle que la liste montre pour cette fenêtre-ci : la principale, plutôt que sa boîte de dialogue.
pub fn listed(h: HWND) -> Option<HWND> {
    unsafe {
        if h.is_invalid() || !IsWindowVisible(h).as_bool() {
            return None;
        }
        let root = GetAncestor(h, GA_ROOTOWNER);
        if root == h || root.is_invalid() || style(h).contains(WS_EX_APPWINDOW) {
            return counts(h).then_some(h);
        }
        if counts(root) {
            return Some(root);
        }
        // Celle à qui elle appartient ne se voit pas : seule compte la dernière utilisée des siennes.
        (last_used(root) == h && counts(h)).then_some(h)
    }
}
/// Toutes, de la plus haute à la plus basse.
pub fn all() -> Vec<HWND> {
    unsafe extern "system" fn one(h: HWND, to: LPARAM) -> BOOL {
        (*(to.0 as *mut Vec<HWND>)).push(h);
        true.into()
    }
    let (mut every, mut v): (Vec<HWND>, Vec<HWND>) = (vec![], vec![]);
    unsafe {
        let _ = EnumWindows(Some(one), LPARAM(&mut every as *mut _ as isize));
    }
    for w in every.into_iter().filter_map(listed) {
        if !v.contains(&w) {
            v.push(w);
        }
    }
    v
}

pub fn name(h: HWND) -> String {
    let mut b = [0u16; 512];
    unsafe { GetWindowTextW(h, &mut b) };
    text(&b).trim().to_string()
}
/// Sa taille à l'écran, ou celle qu'elle retrouvera si elle est réduite.
pub fn size(h: HWND) -> Vec2 {
    let mut r = RECT::default();
    unsafe {
        if IsIconic(h).as_bool() {
            let mut p = WINDOWPLACEMENT { length: std::mem::size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
            let _ = GetWindowPlacement(h, &mut p);
            r = p.rcNormalPosition;
        } else if DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as *mut _, std::mem::size_of::<RECT>() as u32).is_err() {
            let _ = GetWindowRect(h, &mut r);
        }
    }
    vec2((r.right - r.left).max(1) as f32, (r.bottom - r.top).max(1) as f32)
}

/// Y va, comme Windows : sa boîte de dialogue d'abord, et une fenêtre réduite retrouve sa taille.
pub fn go(h: HWND) {
    let to = last_used(h);
    unsafe { SwitchToThisWindow(if IsWindowVisible(to).as_bool() { to } else { h }, true) };
}

// ---------------- Les icônes ----------------

/// Son icône : celle de l'application si Windows la connaît, sinon celle que la fenêtre donne, sinon celle du programme.
/// À appeler depuis un fil à part : une application occupée met parfois du temps à répondre.
pub fn icon(h: HWND) -> Option<ColorImage> {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    known(h, pid).or_else(|| given(h)).or_else(|| program(pid))
}
fn item(path: &str) -> Option<IShellItem> {
    let p = wide(path);
    unsafe { SHCreateItemFromParsingName(PCWSTR(p.as_ptr()), None) }.ok()
}
fn known(h: HWND, pid: u32) -> Option<ColorImage> {
    unsafe {
        // Une application du Store vit dans une fenêtre de Windows : c'est elle qui dit son nom.
        let of_window = || -> Option<String> {
            let s: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
            let id = s.GetValue(&PKEY_AppUserModel_ID).ok()?.to_string();
            (!id.is_empty()).then_some(id)
        };
        let of_process = || -> Option<String> {
            let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
            let (mut b, mut n) = ([0u16; 256], 256);
            let r = GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr())));
            let _ = CloseHandle(p);
            r.is_ok().then(|| text(&b))
        };
        let id = of_window().or_else(of_process)?;
        applis::icon_of(&item(&format!("shell:AppsFolder\\{id}"))?)
    }
}
fn given(h: HWND) -> Option<ColorImage> {
    unsafe {
        let ask = |which: u32| {
            let mut out = 0usize;
            let ok = SendMessageTimeoutW(h, WM_GETICON, WPARAM(which as usize), LPARAM(0), SMTO_ABORTIFHUNG | SMTO_BLOCK, 100, Some(&mut out)).0 != 0;
            (ok && out != 0).then_some(HICON(out as *mut _))
        };
        let class = |which| Some(HICON(GetClassLongPtrW(h, which) as *mut _)).filter(|i| !i.is_invalid());
        let i = ask(ICON_BIG).or_else(|| class(GCLP_HICON)).or_else(|| ask(ICON_SMALL2)).or_else(|| ask(ICON_SMALL)).or_else(|| class(GCLP_HICONSM))?;
        let mut parts = ICONINFO::default();
        GetIconInfo(i, &mut parts).ok()?;
        let mut image = (!parts.hbmColor.is_invalid()).then(|| applis::pixels(parts.hbmColor, false)).flatten();
        if let Some(i) = image.as_mut().filter(|i| i.pixels().iter().all(|p| p.a() == 255)) {
            // Une vieille icône : ce qui est transparent est dit à part.
            if let Some(m) = applis::pixels(parts.hbmMask, false).filter(|m| m.resolution() == i.resolution()) {
                i.pixels_mut().iter_mut().zip(m.pixels()).filter(|(_, m)| m.r() > 128).for_each(|(p, _)| *p = Color32::TRANSPARENT);
            }
        }
        let _ = DeleteObject(parts.hbmColor.into());
        let _ = DeleteObject(parts.hbmMask.into());
        image
    }
}
fn program(pid: u32) -> Option<ColorImage> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 1024], 1024);
        let ok = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(b.as_mut_ptr()), &mut n).is_ok();
        let _ = CloseHandle(p);
        ok.then(|| item(&text(&b[..n as usize]))).flatten().and_then(|i| applis::icon_of(&i))
    }
}

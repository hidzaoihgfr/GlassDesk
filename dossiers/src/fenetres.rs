//! Les fenêtres de dossiers : le flou de Windows passe derrière toute la fenêtre, et plus seulement derrière ses onglets.
use crate::liens::*;
use crate::{is_on, peinture};
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use windows_core::{w, BOOL, PCWSTR};

/// Ce qu'on retient d'une fenêtre, pour la rendre à Windows telle qu'il la voulait.
#[derive(Clone, Copy, Default)]
struct Frame {
    /// Notre place est prise dans ses messages.
    held: bool,
    /// Le fil qui la tient.
    thread: u32,
    closing: bool,
    /// Le verre est posé.
    glass: bool,
    /// Le fond et le cadre voulus par Windows.
    kind: Option<i32>,
    edge: Option<[i32; 4]>,
}
static ALL: Mutex<Option<HashMap<isize, Frame>>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut HashMap<isize, Frame>) -> T) -> T {
    f(ALL.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default())
}

pub fn is_class(h: HWND, name: &str) -> bool {
    let mut b = [0u16; 64];
    let n = unsafe { GetClassNameW(h, &mut b) }.max(0) as usize;
    n == name.len() && b[..n].iter().zip(name.bytes()).all(|(a, b)| *a == b as u16)
}
/// La fenêtre de dossier qui contient ce morceau.
pub fn folder(h: HWND) -> Option<HWND> {
    thread_local!(static LAST: Cell<(isize, bool)> = const { Cell::new((0, false)) });
    if h.0.is_null() {
        return None;
    }
    let root = unsafe { GetAncestor(h, GA_ROOT) };
    let key = root.0 as isize;
    if key == 0 {
        return None;
    }
    let (last, ours) = LAST.get();
    let ours = if last == key { ours } else { is_class(root, "CabinetWClass") };
    LAST.set((key, ours));
    ours.then_some(root)
}
/// Ce morceau est-il à peindre en verre ? La première fois qu'une fenêtre se dessine, elle est prise en main.
pub fn is_glass(h: HWND) -> bool {
    if !is_on() {
        return false;
    }
    let Some(root) = folder(h) else { return false };
    if !with(|a| a.get(&(root.0 as isize)).is_some_and(|f| f.held)) {
        hold(root);
    }
    with(|a| a.get(&(root.0 as isize)).is_some_and(|f| f.held))
}

/// Notre message : la fenêtre se met en verre, ou redevient celle de Windows, selon ce qui est demandé à cet instant.
fn tend_message() -> u32 {
    static M: OnceLock<u32> = OnceLock::new();
    *M.get_or_init(|| unsafe { RegisterWindowMessageW(w!("GlassDeskDossier")) })
}
/// Prend place dans les messages de cette fenêtre. Seulement depuis son propre fil.
fn hold(root: HWND) {
    unsafe {
        // Le Panneau de configuration s'ouvre aussi dans une fenêtre de dossier, mais il est resté clair, et fait autrement : il le reste.
        let is_new = FindWindowExW(Some(root), None, w!("Microsoft.UI.Content.DesktopChildSiteBridge"), PCWSTR::null()).is_ok_and(|h| !h.0.is_null());
        if !is_new || GetWindowThreadProcessId(root, None) != GetCurrentThreadId() || !SetWindowSubclass(root, Some(on_message), 1, 0).as_bool() {
            return;
        }
        with(|a| {
            let f = a.entry(root.0 as isize).or_default();
            (f.held, f.thread) = (true, GetCurrentThreadId());
        });
        let _ = PostMessageW(Some(root), tend_message(), WPARAM(0), LPARAM(0));
    }
}
unsafe extern "system" fn on_message(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    thread_local!(static SEEN: std::cell::RefCell<Vec<(u32, usize, isize, std::time::Instant)>> = const { std::cell::RefCell::new(vec![]) });
    SEEN.with(|s| {
        if let Ok(mut s) = s.try_borrow_mut() {
            if !matches!(msg, 0x20 | 0x84 | 0xA0 | 0x200 | 0x7f | 0xd | 0xe) {
                s.push((msg, wp.0, lp.0, std::time::Instant::now()));
            }
            let n = s.len();
            if n > 60 {
                s.drain(..n - 30);
            }
            if msg == WM_DESTROY {
                let t: Vec<String> = s.iter().rev().take(22).rev().map(|(m, w, l, t)| format!("{m:#x}({w:x},{l:x}) -{}", t.elapsed().as_millis())).collect();
                crate::say(&format!("chemin : {}", t.join(" ")));
            }
        }
    });
    match msg {
        WM_CLOSE if !crate::attente::may_close(h) => return LRESULT(0),
        // Elle se ferme, et ses morceaux sont encore là : c'est le moment de les lâcher. Retenus, ils resteraient en mémoire pour toujours.
        WM_DESTROY => {
            let me = GetCurrentThreadId();
            crate::attente::closes(h);
            with(|a| a.entry(h.0 as isize).or_default().closing = true);
            if with(|a| !a.values().any(|f| f.thread == me && !f.closing)) {
                crate::safely(crate::morceaux::let_go);
            }
        }
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(on_message), 1);
            with(|a| a.remove(&(h.0 as isize)));
        }
        // Le flou de Windows s'éteint quand une fenêtre n'est plus devant : pour lui, celle-ci l'est toujours.
        WM_NCACTIVATE if with(|a| a.get(&(h.0 as isize)).is_some_and(|f| f.glass)) => {
            DefSubclassProc(h, msg, WPARAM(1), lp);
            return LRESULT(1);
        }
        WM_SETTINGCHANGE | WM_THEMECHANGED => {
            crate::hint();
        }
        // Les boutons de la fenêtre changent quand elle s'agrandit.
        WM_SIZE if with(|a| a.get(&(h.0 as isize)).is_some_and(|f| f.glass)) => {
            let _ = RedrawWindow(Some(h), None, None, RDW_INVALIDATE | RDW_ERASE);
        }
        m if m == tend_message() => {
            crate::safely(|| tend(h));
            return LRESULT(0);
        }
        _ => {}
    }
    DefSubclassProc(h, msg, wp, lp)
}
pub fn redraw(h: HWND, now: bool) {
    let how = RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN;
    let _ = unsafe { RedrawWindow(Some(h), None, None, if now { how | RDW_UPDATENOW } else { how }) };
}
/// Le bord de la fenêtre, là où le verre prend la lumière.
const RIM: u32 = 0x0058_5858;
fn tend(h: HWND) {
    let (on, f) = (is_on(), with(|a| a.get(&(h.0 as isize)).copied().unwrap_or_default()));
    if on {
        stand_by(h);
    }
    if on == f.glass {
        return;
    }
    if on {
        let kind = f.kind.or_else(|| attribute(h, DWMWA_SYSTEMBACKDROP_TYPE));
        // D'abord tout repeindre sur fond sombre, puis laisser passer la lumière : rien ne clignote.
        redraw(h, true);
        with(|a| {
            let e = a.entry(h.0 as isize).or_default();
            (e.glass, e.kind) = (true, kind);
        });
        set_edge(h, [-1; 4]);
        set_attribute(h, DWMWA_SYSTEMBACKDROP_TYPE, 3);
        set_attribute(h, DWMWA_BORDER_COLOR, RIM as i32);
        let _ = unsafe { DefSubclassProc(h, WM_NCACTIVATE, WPARAM(1), LPARAM(0)) };
        crate::seek();
    } else {
        with(|a| a.entry(h.0 as isize).or_default().glass = false);
        set_attribute(h, DWMWA_SYSTEMBACKDROP_TYPE, f.kind.unwrap_or(4));
        // La couleur que Windows choisit de lui-même.
        set_attribute(h, DWMWA_BORDER_COLOR, -1);
        set_edge(h, f.edge.unwrap_or_else(|| [0, 0, top(h), 0]));
        redraw(h, true);
    }
}
/// Là où l'explorateur loge ses morceaux les plus récents, comme l'accueil ou le volet « Détails ». Ils couvrent tout, alors Windows ne
/// peint pas derrière eux : à travers le verre, on y verrait ce qu'il y avait avant.
const ROOMS: [&str; 2] = ["FileExplorer_FolderViewIsland", "DetailsPaneHwndHostClass"];
/// Le volet de gauche, pour son défilement : Windows le dessine au bord, sans passer par nous.
const TREE: &str = "SysTreeView32";
/// Ce morceau de la fenêtre demande-t-il un soin particulier ?
pub fn is_special(h: HWND) -> bool {
    is_class(h, TREE) || ROOMS.iter().any(|n| is_class(h, n))
}
fn stand_by(h: HWND) {
    unsafe extern "system" fn one(h: HWND, _: LPARAM) -> BOOL {
        if is_class(h, TREE) {
            if SetWindowSubclass(h, Some(on_tree), 1, 0).as_bool() {
                edge(h);
            }
        } else if is_special(h) && SetWindowSubclass(h, Some(on_room), 1, 0).as_bool() {
            behind(h);
        }
        true.into()
    }
    let _ = unsafe { EnumChildWindows(Some(h), Some(one), LPARAM(0)) };
}
/// Du verre derrière ce morceau, sous ce qu'il contient aussi.
fn behind(h: HWND) {
    crate::safely(|| unsafe {
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        let dc = GetDCEx(Some(h), None, DCX_CACHE);
        if !dc.0.is_null() {
            peinture::darken(dc, r);
            ReleaseDC(Some(h), dc);
        }
    });
}
unsafe extern "system" fn on_room(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    let r = DefSubclassProc(h, msg, wp, lp);
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(on_room), 1);
        }
        WM_ERASEBKGND | WM_PAINT | WM_SIZE | WM_SHOWWINDOW | WM_WINDOWPOSCHANGED if is_glass(h) => behind(h),
        _ => {}
    }
    r
}
/// Le défilement au bord du volet, tel qu'il est maintenant.
fn edge(h: HWND) {
    crate::safely(|| unsafe {
        let mut all = RECT::default();
        let _ = GetWindowRect(h, &mut all);
        for which in [OBJID_VSCROLL, OBJID_HSCROLL] {
            let mut i = SCROLLBARINFO { cbSize: std::mem::size_of::<SCROLLBARINFO>() as u32, ..Default::default() };
            const HIDDEN: u32 = 0x8000 | 0x1_0000;
            if GetScrollBarInfo(h, which, &mut i).is_err() || i.rgstate[0] & HIDDEN != 0 {
                continue;
            }
            let r = i.rcScrollBar;
            let dc = GetWindowDC(Some(h));
            peinture::soak(dc, RECT { left: r.left - all.left, top: r.top - all.top, right: r.right - all.left, bottom: r.bottom - all.top });
            ReleaseDC(Some(h), dc);
        }
    });
}
unsafe extern "system" fn on_tree(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM, _: usize, _: usize) -> LRESULT {
    let r = DefSubclassProc(h, msg, wp, lp);
    match msg {
        WM_NCDESTROY => {
            let _ = RemoveWindowSubclass(h, Some(on_tree), 1);
        }
        // Les plus fréquents, qui n'y changent rien.
        WM_NCHITTEST | WM_SETCURSOR | WM_MOUSEMOVE => {}
        _ if is_glass(h) => edge(h),
        _ => {}
    }
    r
}
/// Un nouveau morceau vient d'arriver dans cette fenêtre.
pub fn look_again(h: HWND) {
    if let Some(root) = folder(h) {
        let _ = unsafe { PostMessageW(Some(root), tend_message(), WPARAM(0), LPARAM(0)) };
    }
}
/// Les boutons pour réduire, agrandir et fermer : leur place à tous, vue de l'intérieur de la fenêtre, et où commence et finit chacun.
pub fn buttons(h: HWND) -> Option<(RECT, [(i32, i32); 3])> {
    unsafe {
        let (mut r, mut all, mut at) = (RECT::default(), RECT::default(), POINT::default());
        DwmGetWindowAttribute(h, DWMWA_CAPTION_BUTTON_BOUNDS, &mut r as *mut _ as *mut _, 16).ok()?;
        GetWindowRect(h, &mut all).ok()?;
        ClientToScreen(h, &mut at).ok().ok()?;
        if r.right <= r.left || r.bottom <= r.top {
            return None;
        }
        // Windows ne dit pas où s'arrête chacun, mais sait lequel est sous la souris.
        let y = all.top + (r.top + r.bottom) / 2;
        let mut each = [(0, 0); 3];
        for x in r.left..r.right {
            let (mut what, sx) = (LRESULT(0), all.left + x);
            let to = LPARAM(((y as u16 as u32) << 16 | sx as u16 as u32) as isize);
            if !DwmDefWindowProc(h, WM_NCHITTEST, WPARAM(0), to, &mut what).as_bool() {
                continue;
            }
            let Some(n) = [HTMINBUTTON, HTMAXBUTTON, HTCLOSE].iter().position(|w| *w as isize == what.0) else { continue };
            let e = &mut each[n];
            *e = if e.1 == 0 { (x - r.left, x - r.left + 1) } else { (e.0, x - r.left + 1) };
        }
        let (x, y) = (all.left - at.x, all.top - at.y);
        // Agrandie, la fenêtre dépasse de l'écran par le haut : Windows compte ce bord, mais dessine ses boutons dessous.
        let mut screen = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
        let out = IsZoomed(h).as_bool() && GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut screen).as_bool();
        let y = if out { y + (screen.rcWork.top - all.top).max(0) } else { y };
        Some((RECT { left: r.left + x, top: r.top + y, right: r.right + x, bottom: r.bottom + y }, each))
    }
}

/// Les fenêtres de dossiers de ce programme.
fn all() -> Vec<HWND> {
    unsafe extern "system" fn one(h: HWND, to: LPARAM) -> BOOL {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == GetCurrentProcessId() && is_class(h, "CabinetWClass") {
            (*(to.0 as *mut Vec<HWND>)).push(h);
        }
        true.into()
    }
    let mut v: Vec<HWND> = vec![];
    let _ = unsafe { EnumWindows(Some(one), LPARAM(&mut v as *mut _ as isize)) };
    v
}
/// Une fenêtre de dossier ouverte dans ce programme, et si elle est en main.
pub struct Open {
    pub window: isize,
    pub thread: u32,
    pub held: bool,
}
pub fn open() -> Vec<Open> {
    all()
        .into_iter()
        .filter(|h| unsafe { FindWindowExW(Some(*h), None, w!("Microsoft.UI.Content.DesktopChildSiteBridge"), PCWSTR::null()) }.is_ok_and(|p| !p.0.is_null()))
        .map(|h| Open { window: h.0 as isize, thread: unsafe { GetWindowThreadProcessId(h, None) }, held: with(|a| a.get(&(h.0 as isize)).is_some_and(|f| f.held)) })
        .collect()
}
/// Une partie d'une fenêtre de dossier dessinée avec WinUI : le haut, l'accueil, le volet « Détails ».
pub fn is_part(h: HWND) -> bool {
    is_class(h, PART) && folder(h).is_some()
}
const PART: &str = "Microsoft.UI.Content.DesktopChildSiteBridge";
/// Combien il y en a, dans les fenêtres que nous tenons.
pub fn parts() -> usize {
    unsafe extern "system" fn one(h: HWND, to: LPARAM) -> BOOL {
        // Celles d'un onglet caché aussi : leurs morceaux sont connus, eux aussi.
        if is_class(h, PART) {
            *(to.0 as *mut usize) += 1;
        }
        true.into()
    }
    let mut n = 0usize;
    for h in all() {
        if with(|a| a.get(&(h.0 as isize)).is_some_and(|f| f.held && !f.closing)) {
            let _ = unsafe { EnumChildWindows(Some(h), Some(one), LPARAM(&mut n as *mut _ as isize)) };
        }
    }
    n
}
/// Ce fil tient-il une fenêtre de dossier, même en train de se fermer ?
pub fn has_folder() -> bool {
    let me = unsafe { GetCurrentThreadId() };
    all().into_iter().any(|h| unsafe { GetWindowThreadProcessId(h, None) } == me)
}
/// Et qui n'est pas en train de se fermer ?
pub fn is_mine() -> bool {
    let me = unsafe { GetCurrentThreadId() };
    all().into_iter().any(|h| unsafe { GetWindowThreadProcessId(h, None) } == me && !with(|a| a.get(&(h.0 as isize)).is_some_and(|f| f.closing)))
}
/// Toutes se mettent à jour.
pub fn tell_all() {
    for h in all() {
        if with(|a| a.get(&(h.0 as isize)).is_some_and(|f| f.held)) {
            let _ = unsafe { PostMessageW(Some(h), tend_message(), WPARAM(0), LPARAM(0)) };
        } else if is_on() {
            // Pas encore prise en main : elle le sera en se redessinant.
            redraw(h, false);
        }
    }
}
/// La hauteur du cadre que Windows donne à ses onglets : jusqu'où commence le contenu. Sert quand on est arrivé après lui.
fn top(h: HWND) -> i32 {
    unsafe {
        let (mut all, mut inner, mut client) = (RECT::default(), RECT::default(), RECT::default());
        let Ok(tab) = FindWindowExW(Some(h), None, w!("ShellTabWindowClass"), PCWSTR::null()) else { return 0 };
        let _ = (GetWindowRect(h, &mut all), GetWindowRect(tab, &mut inner), GetClientRect(h, &mut client));
        (inner.top - all.top).clamp(0, client.bottom)
    }
}

fn attribute(h: HWND, what: DWMWINDOWATTRIBUTE) -> Option<i32> {
    let mut v = 0i32;
    unsafe { DwmGetWindowAttribute(h, what, &mut v as *mut _ as *mut _, 4) }.is_ok().then_some(v)
}
fn set_attribute(h: HWND, what: DWMWINDOWATTRIBUTE, v: i32) {
    let _ = unsafe { DwmSetWindowAttribute(h, what, &v as *const _ as *const _, 4) };
}
fn set_edge(h: HWND, m: [i32; 4]) {
    let _ = unsafe { DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: m[0], cxRightWidth: m[1], cyTopHeight: m[2], cyBottomHeight: m[3] }) };
}
/// Windows règle le cadre d'une fenêtre de dossier : c'est noté, et le nôtre reste. `true` : ne pas le laisser faire.
pub fn wants_edge(h: HWND, m: [i32; 4]) -> bool {
    if folder(h) != Some(h) {
        return false;
    }
    with(|a| {
        let f = a.entry(h.0 as isize).or_default();
        f.edge = Some(m);
        f.glass
    })
}
/// Pareil pour son fond.
pub fn wants_kind(h: HWND, v: i32) -> bool {
    if folder(h) != Some(h) {
        return false;
    }
    with(|a| {
        let f = a.entry(h.0 as isize).or_default();
        f.kind = Some(v);
        f.glass
    })
}

/// Windows est-il en sombre ? En clair, ses textes sont noirs : ils ne se liraient pas sur du verre sombre.
pub fn is_dark() -> bool {
    unsafe {
        let (mut v, mut n) = (1u32, 4u32);
        let r = RegGetValueW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"), w!("AppsUseLightTheme"), RRF_RT_REG_DWORD, None, Some(&mut v as *mut _ as *mut _), Some(&mut n));
        let mut c = HIGHCONTRASTW { cbSize: std::mem::size_of::<HIGHCONTRASTW>() as u32, ..Default::default() };
        let _ = SystemParametersInfoW(SPI_GETHIGHCONTRAST, c.cbSize, Some(&mut c as *mut _ as *mut _), Default::default());
        r.0 == 0 && v == 0 && c.dwFlags.0 & HCF_HIGHCONTRASTON.0 == 0
    }
}
/// Une petite fenêtre que Windows pose dans un dossier, comme celle pour renommer : opaque, sinon son texte se perdrait.
pub fn make_solid(h: HWND) {
    unsafe {
        let s = GetWindowLongW(h, GWL_EXSTYLE);
        if s as u32 & WS_EX_LAYERED.0 == 0 {
            SetWindowLongW(h, GWL_EXSTYLE, s | WS_EX_LAYERED.0 as i32);
            let _ = SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA);
            redraw(h, false);
        }
    }
}

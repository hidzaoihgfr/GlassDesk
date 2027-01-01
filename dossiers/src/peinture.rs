//! Ce que l'explorateur peint : la liste des fichiers, le volet de gauche et les défilements sont dessinés d'abord en mémoire, puis
//! posés à l'écran. C'est à cet instant qu'ils deviennent du verre. Les lignes choisies ou survolées, elles, sont dessinées ici.
//!
//! Pour cela, quelques fonctions que trois bibliothèques de l'explorateur demandent à Windows passent d'abord par ici. Rien n'est changé
//! dans le code de Windows : seulement les adresses que ces bibliothèques ont notées. Partout ailleurs que dans une fenêtre de dossier en
//! verre, la fonction de Windows est appelée telle quelle.
use crate::fenetres::{is_class, is_glass, make_solid, wants_edge, wants_kind};
use crate::liens::*;
use crate::pixels::{glass, glaze, tile, Tile, VEIL};
use crate::{is_on, safely};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::OnceLock;
use windows_core::{w, BOOL, HRESULT, PCSTR, PCWSTR};

// ---------------- Les fonctions de Windows ----------------

type Begin = unsafe extern "system" fn(HDC, *const RECT, i32, *const c_void, *mut HDC) -> isize;
type End = unsafe extern "system" fn(isize, BOOL) -> HRESULT;
type Theme = unsafe extern "system" fn(HTHEME, HDC, i32, i32, *const RECT, *const c_void) -> HRESULT;
type Copy9 = unsafe extern "system" fn(HDC, i32, i32, i32, i32, HDC, i32, i32, u32) -> BOOL;
type Fill = unsafe extern "system" fn(HDC, *const RECT, HBRUSH) -> i32;
type Out = unsafe extern "system" fn(HDC, i32, i32, u32, *const RECT, *const u16, u32, *const i32) -> BOOL;
type Extend = unsafe extern "system" fn(HWND, *const MARGINS) -> HRESULT;
type Attribute = unsafe extern "system" fn(HWND, u32, *const c_void, u32) -> HRESULT;

const BEGIN: usize = 0;
const END: usize = 1;
const THEME: usize = 2;
const THEME_EX: usize = 3;
const COPY: usize = 4;
const FILL: usize = 5;
const OUT: usize = 6;
const EXTEND: usize = 7;
const ATTRIBUTE: usize = 8;
/// La même que `COPY`, pour la bibliothèque qui dessine les défilements.
const COPY_BARS: usize = 9;
/// Le nom de chaque fonction, et où elle est.
const NAMES: [(&CStr, PCWSTR); 10] = [
    (c"BeginBufferedPaint", w!("uxtheme.dll")),
    (c"EndBufferedPaint", w!("uxtheme.dll")),
    (c"DrawThemeBackground", w!("uxtheme.dll")),
    (c"DrawThemeBackgroundEx", w!("uxtheme.dll")),
    (c"BitBlt", w!("gdi32.dll")),
    (c"FillRect", w!("user32.dll")),
    (c"ExtTextOutW", w!("gdi32.dll")),
    (c"DwmExtendFrameIntoClientArea", w!("dwmapi.dll")),
    (c"DwmSetWindowAttribute", w!("dwmapi.dll")),
    (c"BitBlt", w!("gdi32.dll")),
];
/// Les nôtres, dans le même ordre.
fn ours(n: usize) -> usize {
    match n {
        BEGIN => begin as *const () as usize,
        END => end as *const () as usize,
        THEME => theme as *const () as usize,
        THEME_EX => theme_ex as *const () as usize,
        COPY => copy as *const () as usize,
        FILL => fill as *const () as usize,
        OUT => out as *const () as usize,
        EXTEND => extend as *const () as usize,
        COPY_BARS => copy_bars as *const () as usize,
        _ => attribute as *const () as usize,
    }
}
static REAL: OnceLock<[usize; NAMES.len()]> = OnceLock::new();
fn real(n: usize) -> usize {
    REAL.get_or_init(|| NAMES.map(|(name, dll)| unsafe { GetModuleHandleW(dll).ok().and_then(|m| GetProcAddress(m, PCSTR(name.as_ptr() as *const u8))).map_or(0, |f| f as usize) }))[n]
}
/// La fonction de Windows, telle quelle. Nos remplaçantes ne sont posées que si elle existe.
macro_rules! real {
    ($n:expr, $t:ty) => {
        std::mem::transmute::<usize, $t>(real($n))
    };
}

// ---------------- Ce qui se dessine en ce moment ----------------

/// Un dessin en mémoire, avant d'être posé à l'écran.
#[derive(Clone, Copy)]
struct Draft {
    key: isize,
    dc: HDC,
    scale: f32,
}
thread_local! {
    static DRAFTS: RefCell<Vec<Draft>> = const { RefCell::new(vec![]) };
    /// La dernière fenêtre en verre de ce fil, à cette échelle.
    static NEAR: Cell<Option<f32>> = const { Cell::new(None) };
}
fn draft() -> Option<Draft> {
    DRAFTS.with(|d| d.try_borrow().ok().and_then(|d| d.last().copied()))
}
fn scale(h: HWND) -> f32 {
    let s = unsafe { GetDpiForWindow(h) }.max(96) as f32 / 96.0;
    NEAR.set(Some(s));
    s
}

unsafe extern "system" fn begin(to: HDC, r: *const RECT, how: i32, more: *const c_void, dc: *mut HDC) -> isize {
    let go = real!(BEGIN, Begin);
    let h = if is_on() { WindowFromDC(to) } else { HWND::default() };
    if !is_glass(h) {
        return go(to, r, how, more, dc);
    }
    // Le même dessin, rangé de façon à pouvoir y toucher : des lignes de haut en bas, quatre octets par pixel.
    const TOP_DOWN: i32 = 2;
    let key = go(to, r, TOP_DOWN, more, dc);
    if key != 0 && !dc.is_null() {
        let new = Draft { key, dc: *dc, scale: scale(h) };
        DRAFTS.with(|d| d.try_borrow_mut().map(|mut d| d.push(new)).ok());
    }
    key
}
unsafe extern "system" fn end(key: isize, show: BOOL) -> HRESULT {
    let ours = DRAFTS.with(|d| {
        let mut d = d.try_borrow_mut().ok()?;
        let at = d.iter().rposition(|d| d.key == key)?;
        Some(d.remove(at))
    });
    if ours.is_some() && show.as_bool() {
        safely(|| {
            if let Some((all, wide, w, h)) = bits(key) {
                glaze(all, wide, w, h, VEIL, false);
            }
        });
    }
    real!(END, End)(key, show)
}
/// Les pixels d'un dessin : tous, combien par ligne, puis sa largeur et sa hauteur.
fn bits(key: isize) -> Option<(&'static mut [u32], usize, usize, usize)> {
    unsafe {
        let (mut at, mut wide) = (std::ptr::null_mut::<RGBQUAD>(), 0i32);
        let _ = GdiFlush();
        GetBufferedPaintBits(key, &mut at, &mut wide).ok()?;
        let r = GetBufferedPaintTargetRect(key).ok()?;
        let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
        if at.is_null() || wide < w as i32 || r.right <= r.left || r.bottom <= r.top {
            return None;
        }
        // La dernière ligne s'arrête avec le dessin : rien ne dit que la mémoire continue après.
        Some((std::slice::from_raw_parts_mut(at as *mut u32, wide as usize * (h - 1) + w), wide as usize, w, h))
    }
}

/// Le volet de gauche et les défilements passent par leur propre mémoire, et arrivent à l'écran par ici.
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn copy(to: HDC, x: i32, y: i32, w: i32, h: i32, from: HDC, a: i32, b: i32, how: u32) -> BOOL {
    let on = if is_on() { WindowFromDC(to) } else { HWND::default() };
    let scroll = !on.0.is_null() && is_class(on, "ScrollBar");
    copied(to, x, y, w, h, from, a, b, how, on, scroll || !on.0.is_null() && is_class(on, "SysTreeView32"), scroll)
}
/// Le défilement au bord du volet : Windows le dessine à part, et le dit opaque.
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn copy_bars(to: HDC, x: i32, y: i32, w: i32, h: i32, from: HDC, a: i32, b: i32, how: u32) -> BOOL {
    let on = if is_on() { WindowFromDC(to) } else { HWND::default() };
    copied(to, x, y, w, h, from, a, b, how, on, !on.0.is_null() && is_class(on, "SysTreeView32"), true)
}
#[allow(clippy::too_many_arguments)]
unsafe fn copied(to: HDC, x: i32, y: i32, w: i32, h: i32, from: HDC, a: i32, b: i32, how: u32, on: HWND, ours: bool, solid: bool) -> BOOL {
    let go = real!(COPY, Copy9);
    if ours && how == SRCCOPY.0 && w > 0 && h > 0 && is_glass(on) {
        scale(on);
        let mut done = None;
        safely(|| {
            done = sheet(w, h, |dc, all| {
                let _ = go(dc, 0, 0, w, h, from, a, b, how);
                let _ = GdiFlush();
                glaze(all, w as usize, w as usize, h as usize, VEIL, solid);
                go(to, x, y, w, h, dc, 0, 0, how)
            })
        });
        if let Some(r) = done.filter(|r| r.as_bool()) {
            return r;
        }
    }
    go(to, x, y, w, h, from, a, b, how)
}

/// Une feuille de cette taille, le temps d'un dessin.
fn sheet<T>(w: i32, h: i32, f: impl FnOnce(HDC, &mut [u32]) -> T) -> Option<T> {
    let p = Picture::new(w, h)?;
    let all = unsafe { std::slice::from_raw_parts_mut(p.bits, (w * h) as usize) };
    Some(f(p.dc, all))
}
/// Un dessin à nous.
struct Picture {
    dc: HDC,
    bmp: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u32,
}
impl Picture {
    fn new(w: i32, h: i32) -> Option<Picture> {
        if w <= 0 || h <= 0 || w > 16384 || h > 16384 {
            return None;
        }
        unsafe {
            let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
            let dc = CreateCompatibleDC(None);
            let mut at = std::ptr::null_mut();
            match CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut at, None, 0) {
                Ok(bmp) if !at.is_null() => Some(Picture { dc, bmp, old: SelectObject(dc, HGDIOBJ(bmp.0)), bits: at as *mut u32 }),
                _ => {
                    let _ = DeleteDC(dc);
                    None
                }
            }
        }
    }
}
impl Drop for Picture {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(HGDIOBJ(self.bmp.0));
            let _ = DeleteDC(self.dc);
        }
    }
}

// ---------------- Les lignes, les en-têtes ----------------

/// Pose une plaque de verre ici.
fn lay(dc: HDC, r: RECT, scale: f32, how: Tile) -> Option<()> {
    thread_local!(static MADE: RefCell<HashMap<(i32, i32, Tile), Picture>> = RefCell::default());
    // Un peu d'air entre deux lignes qui se touchent.
    let gap = (scale.round() as i32).max(1);
    let (w, h) = (r.right - r.left - 2 * gap, r.bottom - r.top - 2 * gap);
    if w <= 2 || h <= 2 {
        return None;
    }
    MADE.with(|m| {
        let mut m = m.try_borrow_mut().ok()?;
        if m.len() > 16 {
            m.clear();
        }
        let p = match m.entry((w, h, how)) {
            std::collections::hash_map::Entry::Occupied(e) => e.into_mut(),
            std::collections::hash_map::Entry::Vacant(e) => {
                let p = Picture::new(w, h)?;
                let t = tile(w as usize, h as usize, 7.0 * scale, scale.max(1.0), how);
                unsafe { std::ptr::copy_nonoverlapping(t.as_ptr(), p.bits, t.len()) };
                e.insert(p)
            }
        };
        let mix = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        unsafe { GdiAlphaBlend(dc, r.left + gap, r.top + gap, w, h, p.dc, 0, 0, w, h, mix) }.as_bool().then_some(())
    })
}
/// Le nom de ce que Windows s'apprête à dessiner.
fn class_of(t: HTHEME) -> Option<String> {
    type F = unsafe extern "system" fn(HTHEME, *mut u16, i32) -> HRESULT;
    static AT: OnceLock<usize> = OnceLock::new();
    // Cette fonction n'a pas de nom, seulement un numéro.
    let f = *AT.get_or_init(|| unsafe { GetModuleHandleW(w!("uxtheme.dll")).ok().and_then(|m| GetProcAddress(m, PCSTR(74 as *const u8))).map_or(0, |f| f as usize) });
    if f == 0 {
        return None;
    }
    let mut b = [0u16; 64];
    unsafe { std::mem::transmute::<usize, F>(f)(t, b.as_mut_ptr(), b.len() as i32) }.ok().ok()?;
    Some(String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0)?]))
}
enum Now {
    /// C'est fait, à notre façon.
    Done,
    /// Windows dessine, puis ce fond n'est plus opaque.
    Melt,
    /// Comme Windows veut.
    Theirs,
}
fn restyle(t: HTHEME, dc: HDC, part: i32, state: i32, r: *const RECT, scale: f32) -> Now {
    let (Some(name), false) = (class_of(t), r.is_null()) else { return Now::Theirs };
    let how = match (name.as_str(), part, state) {
        // Une ligne de fichier, ou du volet : survolée, choisie, choisie mais pas devant, ou les deux.
        ("ListView" | "TreeView" | "ItemsView", 1, 2) => Tile::Hover,
        ("ListView" | "TreeView" | "ItemsView", 1, 3) => Tile::Chosen,
        ("ListView" | "TreeView" | "ItemsView", 1, 5) => Tile::Idle,
        ("ListView" | "TreeView" | "ItemsView", 1, 6) => Tile::Both,
        // Là où en est le clavier.
        ("ItemsView", 3, _) => Tile::Edge,
        ("Header" | "CommandModule" | "PreviewPane" | "ShellStatusBarSeparator", ..) => return Now::Melt,
        _ => return Now::Theirs,
    };
    if lay(dc, unsafe { *r }, scale, how).is_some() { Now::Done } else { Now::Theirs }
}
/// Ce fond que Windows vient de peindre n'est plus opaque : il deviendra du verre, comme le reste.
fn melt(d: Draft, r: RECT) {
    let mut p = [POINT { x: r.left, y: r.top }, POINT { x: r.right, y: r.bottom }];
    unsafe {
        let _ = LPtoDP(d.dc, p.as_mut_ptr(), 2);
    }
    let Some((all, wide, w, h)) = bits(d.key) else { return };
    let cut = |v: i32, most: usize| v.clamp(0, most as i32) as usize;
    let (x0, x1, y0, y1) = (cut(p[0].x, w), cut(p[1].x, w), cut(p[0].y, h), cut(p[1].y, h));
    for y in y0..y1 {
        if x0 < x1 {
            all[y * wide + x0..y * wide + x1].iter_mut().for_each(|p| *p &= 0x00ff_ffff);
        }
    }
}
windows_core::link!("gdi32.dll" "system" fn LPtoDP(dc: HDC, at: *mut POINT, n: i32) -> BOOL);

/// Dans le volet de gauche : il n'a pas de dessin à nous en cours, mais il est dans une fenêtre en verre.
unsafe extern "system" fn theme(t: HTHEME, dc: HDC, part: i32, state: i32, r: *const RECT, clip: *const c_void) -> HRESULT {
    themed(THEME, t, dc, part, state, r, clip)
}
unsafe extern "system" fn theme_ex(t: HTHEME, dc: HDC, part: i32, state: i32, r: *const RECT, more: *const c_void) -> HRESULT {
    themed(THEME_EX, t, dc, part, state, r, more)
}
unsafe fn themed(n: usize, t: HTHEME, dc: HDC, part: i32, state: i32, r: *const RECT, more: *const c_void) -> HRESULT {
    let go = real!(n, Theme);
    // La liste et le reste ont toujours un dessin en cours. Le volet, lui, range le sien ailleurs.
    let (d, near) = (draft(), NEAR.get().filter(|_| n == THEME));
    let Some(scale) = d.map(|d| d.scale).or(near).filter(|_| is_on()) else { return go(t, dc, part, state, r, more) };
    let mut now = Now::Theirs;
    safely(|| now = restyle(t, dc, part, state, r, scale));
    if let Now::Done = now {
        return HRESULT(0);
    }
    let done = go(t, dc, part, state, r, more);
    if let (Now::Melt, Some(d)) = (now, d) {
        safely(|| melt(d, *r));
    }
    done
}

// ---------------- Ce qui va droit à l'écran ----------------

/// Un fond sombre posé directement sur une fenêtre de dossier. `true` : c'est du verre à la place.
unsafe fn direct(dc: HDC, r: *const RECT, color: u32) -> bool {
    let (red, green, blue) = (color & 255, color >> 8 & 255, color >> 16 & 255);
    if r.is_null() || red != green || green != blue || red > 0x38 {
        return false;
    }
    let h = WindowFromDC(dc);
    if h.0.is_null() || !is_glass(h) {
        return false;
    }
    if is_class(h, "Edit") {
        make_solid(h);
        return false;
    }
    let (q, mut done) = (*r, false);
    safely(|| {
        done = darken(dc, q).is_some();
        if is_class(h, "CabinetWClass") {
            buttons(dc, h);
        }
    });
    done
}
/// Réduire, agrandir et fermer : Windows les dessine derrière la fenêtre, donc derrière le verre. Les voici devant.
fn buttons(dc: HDC, h: HWND) -> Option<()> {
    type Made = ((i32, i32, bool, [(i32, i32); 3]), Picture);
    thread_local!(static MADE: RefCell<Option<Made>> = const { RefCell::new(None) });
    let (r, each) = crate::fenetres::buttons(h)?;
    let (scale, full) = (scale(h), unsafe { IsZoomed(h) }.as_bool());
    let (w, high) = (r.right - r.left, r.bottom - r.top);
    let key = (w, high, full, each);
    MADE.with(|m| {
        let mut m = m.try_borrow_mut().ok()?;
        if m.as_ref().is_none_or(|m| m.0 != key) {
            let p = Picture::new(w, high)?;
            let all = unsafe { std::slice::from_raw_parts_mut(p.bits, (w * high) as usize) };
            unsafe {
                let font = CreateFontW(-((10.0 * scale).round() as i32), 0, 0, 0, 400, 0, 0, 0, Default::default(), Default::default(), Default::default(), ANTIALIASED_QUALITY, 0, w!("Segoe Fluent Icons"));
                let old = SelectObject(p.dc, HGDIOBJ(font.0));
                SetTextColor(p.dc, COLORREF(0x00ff_ffff));
                SetBkMode(p.dc, TRANSPARENT);
                for (sign, (from, to)) in [0xe921u16, if full { 0xe923 } else { 0xe922 }, 0xe8bb].into_iter().zip(each) {
                    if to > from {
                        let mut s = SIZE::default();
                        let _ = GetTextExtentPoint32W(p.dc, &[sign], &mut s);
                        let _ = TextOutW(p.dc, (from + to - s.cx + 1) / 2, (high - s.cy + 1) / 2, &[sign]);
                    }
                }
                let _ = GdiFlush();
                SelectObject(p.dc, old);
                let _ = DeleteObject(HGDIOBJ(font.0));
            }
            // Du blanc, plus ou moins opaque.
            all.iter_mut().for_each(|p| *p = (*p >> 8 & 255) * 0x0101_0101);
            #[cfg(feature = "essai")]
            crate::say(&format!("boutons : {w}x{high} en {},{}, {each:?}", r.left, r.top));
            *m = Some((key, p));
        }
        let mix = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 };
        unsafe { GdiAlphaBlend(dc, r.left, r.top, w, high, m.as_ref()?.1.dc, 0, 0, w, high, mix) }.as_bool().then_some(())
    })
}
/// Change en verre ce que Windows vient de peindre ici, et qu'il dit opaque. Ce qui est déjà du verre ne l'est plus, et reste.
pub fn soak(dc: HDC, r: RECT) -> Option<()> {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    sheet(w, h, |mem, all| unsafe {
        let go = real!(COPY, Copy9);
        let _ = go(mem, 0, 0, w, h, dc, r.left, r.top, SRCCOPY.0);
        let _ = GdiFlush();
        let mut any = false;
        for p in all.iter_mut().filter(|p| **p >> 24 == 255) {
            (*p, any) = (glass(*p & 0x00ff_ffff, VEIL), true);
        }
        if any {
            let _ = go(dc, r.left, r.top, w, h, mem, 0, 0, SRCCOPY.0);
        }
    })
}
/// Du verre sombre, à la place de ce qu'il y avait.
pub fn darken(dc: HDC, r: RECT) -> Option<()> {
    thread_local!(static DARK: RefCell<Option<Picture>> = const { RefCell::new(None) });
    DARK.with(|p| {
        let mut p = p.try_borrow_mut().ok()?;
        if p.is_none() {
            let new = Picture::new(1, 1)?;
            unsafe { *new.bits = VEIL << 24 };
            *p = Some(new);
        }
        let (w, h, mix) = (r.right - r.left, r.bottom - r.top, BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA as u8 });
        if w <= 0 || h <= 0 {
            return Some(());
        }
        unsafe {
            let _ = PatBlt(dc, r.left, r.top, w, h, BLACKNESS);
            GdiAlphaBlend(dc, r.left, r.top, w, h, p.as_ref()?.dc, 0, 0, 1, 1, mix).as_bool().then_some(())
        }
    })
}
unsafe extern "system" fn fill(dc: HDC, r: *const RECT, b: HBRUSH) -> i32 {
    if is_on() && b.0 as usize > 31 {
        let mut l = LOGBRUSH::default();
        if GetObjectW(HGDIOBJ(b.0), std::mem::size_of::<LOGBRUSH>() as i32, Some(&mut l as *mut _ as *mut _)) != 0 && l.lbStyle.0 == 0 && direct(dc, r, l.lbColor.0) {
            return 1;
        }
    }
    real!(FILL, Fill)(dc, r, b)
}
#[allow(clippy::too_many_arguments)]
unsafe extern "system" fn out(dc: HDC, x: i32, y: i32, how: u32, r: *const RECT, text: *const u16, n: u32, gaps: *const i32) -> BOOL {
    // Windows se sert souvent d'un texte vide pour peindre un fond.
    const OPAQUE: u32 = 2;
    if n == 0 && how & OPAQUE != 0 && is_on() && direct(dc, r, GetBkColor(dc).0) {
        return true.into();
    }
    real!(OUT, Out)(dc, x, y, how, r, text, n, gaps)
}

// ---------------- Le cadre de la fenêtre ----------------

unsafe extern "system" fn extend(h: HWND, m: *const MARGINS) -> HRESULT {
    if !m.is_null() {
        let m = &*m;
        if wants_edge(h, [m.cxLeftWidth, m.cxRightWidth, m.cyTopHeight, m.cyBottomHeight]) {
            return HRESULT(0);
        }
    }
    real!(EXTEND, Extend)(h, m)
}
unsafe extern "system" fn attribute(h: HWND, what: u32, v: *const c_void, n: u32) -> HRESULT {
    if what == DWMWA_SYSTEMBACKDROP_TYPE.0 as u32 && n == 4 && !v.is_null() && wants_kind(h, *(v as *const i32)) {
        return HRESULT(0);
    }
    real!(ATTRIBUTE, Attribute)(h, what, v, n)
}

// ---------------- Prendre place ----------------

/// Qui passe par nous, et pour quoi.
const WHO: [(&str, &[usize]); 13] = [
    ("duser.dll", &[END, BEGIN]),
    ("dui70.dll", &[THEME_EX, THEME, EXTEND, ATTRIBUTE]),
    ("comctl32.dll", &[COPY, THEME, THEME_EX, FILL, OUT]),
    ("explorerframe.dll", &[FILL, OUT, EXTEND, ATTRIBUTE]),
    ("shlwapi.dll", &[OUT]),
    ("uxtheme.dll", &[COPY_BARS, FILL, OUT]),
    ("shell32.dll", &[EXTEND, ATTRIBUTE]),
    ("windows.ui.fileexplorer.dll", &[EXTEND, ATTRIBUTE]),
    ("fileexplorerextensions.dll", &[EXTEND, ATTRIBUTE]),
    ("microsoft.ui.windowing.core.dll", &[EXTEND, ATTRIBUTE]),
    ("microsoft.ui.windowing.dll", &[EXTEND, ATTRIBUTE]),
    ("microsoft.ui.xaml.dll", &[EXTEND, ATTRIBUTE]),
    ("microsoft.internal.frameworkudk.dll", &[EXTEND, ATTRIBUTE]),
];
/// Sans tout cela, le verre serait à moitié posé : mieux vaut ne toucher à rien.
const NEEDED: [(&str, &[usize]); 3] = [("duser.dll", &[END, BEGIN]), ("dui70.dll", &[THEME_EX]), ("comctl32.dll", &[COPY, THEME])];

/// Les bibliothèques de ce programme, et leur nom.
pub fn modules() -> Vec<(HMODULE, String)> {
    unsafe {
        let (mut all, mut n) = (vec![HMODULE::default(); 2048], 0u32);
        if !K32EnumProcessModules(GetCurrentProcess(), all.as_mut_ptr(), (all.len() * 8) as u32, &mut n).as_bool() {
            return vec![];
        }
        all.truncate(n as usize / 8);
        all.into_iter()
            .map(|m| {
                let mut b = [0u16; 320];
                let k = GetModuleFileNameW(Some(m), &mut b) as usize;
                (m, String::from_utf16_lossy(&b[..k]).rsplit('\\').next().unwrap_or_default().to_lowercase())
            })
            .collect()
    }
}

/// Passe par nous, dans chaque bibliothèque déjà là. À refaire quand d'autres arrivent. `true` : tout ce qu'il faut y est.
pub fn settle() -> bool {
    /// Les bibliothèques déjà vues, toutes ensemble.
    static BEFORE: AtomicUsize = AtomicUsize::new(0);
    static READY: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    let mut seen: HashMap<&str, Vec<usize>> = HashMap::new();
    let all = modules();
    let them = all.iter().fold(all.len(), |t, (m, _)| t.rotate_left(5) ^ m.0 as usize);
    if all.is_empty() || BEFORE.swap(them, Relaxed) == them {
        return READY.load(Relaxed);
    }
    for (m, name) in &all {
        if let Some((who, what)) = WHO.iter().find(|w| w.0 == name) {
            let mut got = vec![];
            safely(|| got = unsafe { reroute(m.0 as usize, what) });
            seen.entry(who).or_default().extend(got);
        }
    }
    let ok = NEEDED.iter().all(|(who, what)| seen.get(who).is_some_and(|got| what.iter().all(|w| got.contains(w))));
    #[cfg(feature = "essai")]
    if !ok {
        crate::say(&format!("il manque quelque chose : {seen:?}"));
    }
    READY.store(ok, Relaxed);
    ok
}

unsafe fn at<T: Copy>(base: usize, far: u32) -> T {
    std::ptr::read_unaligned((base + far as usize) as *const T)
}
/// Lit la liste de ce que cette bibliothèque demande à Windows, et y met nos adresses. Renvoie ce qui a été trouvé.
unsafe fn reroute(base: usize, what: &[usize]) -> Vec<usize> {
    let mut got = vec![];
    let head = at::<u32>(base, 0x3c);
    // « PE », pour un programme de 64 bits.
    if at::<u16>(base, 0) != 0x5a4d || at::<u32>(base, head) != 0x4550 || at::<u16>(base, head + 24) != 0x20b {
        return got;
    }
    let list = |n: u32| at::<u32>(base, head + 24 + 112 + n * 8);
    let uxtheme = GetModuleHandleW(w!("uxtheme.dll")).ok();
    let mut table = |from: u32, names: u32, slots: u32| {
        let theirs = CStr::from_ptr((base + from as usize) as *const _).to_bytes();
        for i in 0.. {
            let n = at::<u64>(base, names + i * 8);
            if n == 0 {
                break;
            }
            let found = if n >> 63 == 0 {
                let name = CStr::from_ptr((base + n as usize + 2) as *const _);
                what.iter().copied().find(|w| NAMES[*w].0 == name)
            } else if theirs.eq_ignore_ascii_case(b"uxtheme.dll") {
                // Demandée par son numéro.
                let f = uxtheme.and_then(|m| GetProcAddress(m, PCSTR((n & 0xffff) as *const u8))).map_or(0, |f| f as usize);
                what.iter().copied().find(|w| f != 0 && real(*w) == f)
            } else {
                None
            };
            let Some(w) = found.filter(|w| real(*w) != 0) else { continue };
            let slot = (base + slots as usize + i as usize * 8) as *mut usize;
            if slot.read_volatile() != ours(w) {
                let (mut old, mut last) = (PAGE_PROTECTION_FLAGS(0), PAGE_PROTECTION_FLAGS(0));
                if VirtualProtect(slot as *const _, 8, PAGE_READWRITE, &mut old).is_err() {
                    continue;
                }
                slot.write_volatile(ours(w));
                let _ = VirtualProtect(slot as *const _, 8, old, &mut last);
            }
            got.push(w);
        }
    };
    // Ce qui est demandé d'avance, puis ce qui ne l'est qu'au premier besoin.
    let mut d = list(1);
    while d != 0 && at::<u32>(base, d + 16) != 0 {
        if at::<u32>(base, d) != 0 {
            table(at(base, d + 12), at(base, d), at(base, d + 16));
        }
        d += 20;
    }
    let mut d = list(13);
    while d != 0 && at::<u32>(base, d + 4) != 0 {
        table(at(base, d + 4), at(base, d + 16), at(base, d + 12));
        d += 32;
    }
    got
}

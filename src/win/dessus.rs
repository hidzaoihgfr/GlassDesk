//! Par-dessus un jeu, la barre des tâches vient avec le menu Démarrer, comme avec celui de Windows.
//!
//! Un jeu la cache, même quand il n'est plus devant. Dire à Windows que ce jeu n'est plus en plein écran la fait revenir. Mais elle
//! resterait alors devant lui : dès qu'il reprend la main, il faut redire qu'il est en plein écran. Le jeu, lui, n'en sait rien.
use super::veille;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{channel, Sender};
use std::sync::LazyLock;
use windows::core::{w, Result};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTONULL};
use windows::Win32::System::Com::*;
use windows::Win32::UI::Shell::{ITaskbarList2, TaskbarList};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Le jeu devant lequel la barre est venue, et les vérifications déjà faites depuis qu'il a repris la main.
static GAME: AtomicIsize = AtomicIsize::new(0);
static SEEN: AtomicU32 = AtomicU32::new(0);

/// Un seul fil le dit à Windows, dans l'ordre : la dernière chose dite doit être la dernière entendue.
static TELL: LazyLock<Sender<(isize, bool)>> = LazyLock::new(|| {
    let (tell, told) = channel();
    std::thread::spawn(move || {
        while let Ok((game, full)) = told.recv() {
            say(game, full);
        }
    });
    tell
});
fn say(game: isize, full: bool) {
    let mark = || -> Result<()> {
        unsafe {
            let list: ITaskbarList2 = CoCreateInstance(&TaskbarList, None, CLSCTX_ALL)?;
            list.HrInit()?;
            list.MarkFullscreenWindow(HWND(game as *mut _), full)
        }
    };
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        if let Err(e) = mark() {
            crate::journal!("la barre par-dessus un jeu : {e}");
        }
        CoUninitialize();
    }
}

/// La barre des tâches de l'écran de cette fenêtre est-elle au-dessus d'elle ?
fn is_covered(game: HWND) -> bool {
    let screen = unsafe { MonitorFromWindow(game, MONITOR_DEFAULTTONEAREST) };
    let bar = [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")].into_iter().find_map(|class| {
        let mut last = None;
        for _ in 0..16 {
            let h = unsafe { FindWindowExW(None, last, class, None) }.ok().filter(|h| !h.is_invalid())?;
            if unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONULL) } == screen {
                return Some(h);
            }
            last = Some(h);
        }
        None
    });
    let mut h = game;
    for _ in 0..500 {
        match unsafe { GetWindow(h, GW_HWNDPREV) } {
            Ok(p) if Some(p) == bar => return true,
            Ok(p) if !p.is_invalid() => h = p,
            _ => return false,
        }
    }
    false
}

/// Le menu vient de passer devant ce jeu : la barre aussi, si elle n'y est pas déjà.
pub fn show(game: HWND) {
    if is_covered(game) {
        return;
    }
    SEEN.store(0, Relaxed);
    GAME.store(game.0 as isize, Relaxed);
    let _ = TELL.send((game.0 as isize, false));
}
/// À appeler de temps en temps : le jeu revenu devant, la barre repart derrière lui.
pub fn look() {
    let g = GAME.load(Relaxed);
    let game = HWND(g as *mut _);
    if g == 0 {
        return;
    }
    if !unsafe { IsWindow(Some(game)) }.as_bool() {
        return GAME.store(0, Relaxed);
    }
    // Encore dans le menu, dans la barre ou dans une autre application : elle reste.
    if unsafe { GetForegroundWindow() } != game {
        return SEEN.store(0, Relaxed);
    }
    let n = SEEN.fetch_add(1, Relaxed);
    if n > 0 && !is_covered(game) || n > 12 || !veille::is_full() {
        // Rangée, ou ce jeu est maintenant dans une fenêtre : Windows sait de nouveau s'en occuper seul.
        return GAME.store(0, Relaxed);
    }
    if n % 3 == 0 {
        if n > 0 {
            let _ = TELL.send((g, false));
        }
        let _ = TELL.send((g, true));
    }
}
/// GlassDesk s'en va : ce jeu retrouve son plein écran, même s'il n'est pas devant.
pub fn leave() {
    let g = GAME.swap(0, Relaxed);
    if g != 0 {
        let (done, wait) = channel();
        std::thread::spawn(move || {
            say(g, true);
            let _ = done.send(());
        });
        let _ = wait.recv_timeout(std::time::Duration::from_millis(500));
    }
}

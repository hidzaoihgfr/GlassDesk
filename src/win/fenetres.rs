//! Les fenêtres du fond d'écran. Elles vivent dans celle de l'explorateur : si leur fil traînait, tout le bureau gèlerait.
//! Il ne fait donc que les tenir ; le dessin se fait ailleurs.
use super::bureau::{self, Place};
use anyhow::{Context, Result};
use std::sync::mpsc::{channel, Sender};
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::ValidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::*;

/// Demande à une fenêtre de se fermer : seul le fil qui la tient peut le faire.
const CLOSE: u32 = WM_APP + 1;
/// Une fenêtre est à créer.
const MAKE: u32 = WM_APP + 2;

unsafe extern "system" fn on_message(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_ERASEBKGND => LRESULT(1),
        WM_NCHITTEST => LRESULT(HTTRANSPARENT as isize),
        WM_PAINT => {
            let _ = ValidateRect(Some(h), None);
            LRESULT(0)
        }
        CLOSE => {
            let _ = DestroyWindow(h);
            LRESULT(0)
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

pub fn close(h: HWND) {
    unsafe {
        let _ = PostMessageW(Some(h), CLOSE, WPARAM(0), LPARAM(0));
    }
}

fn window(place: Place, r: RECT) -> Result<HWND> {
    unsafe {
        let me = GetModuleHandleW(None)?;
        let c = WNDCLASSW { lpfnWndProc: Some(on_message), hInstance: me.into(), lpszClassName: w!("GlassDeskFond"), ..Default::default() };
        RegisterClassW(&c);
        let h = CreateWindowExW(WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT, w!("GlassDeskFond"), w!("GlassDesk"), WS_POPUP, 0, 0, 16, 16, None, None, Some(me.into()), None)?;
        if let Err(e) = bureau::settle(h, place, r) {
            let _ = DestroyWindow(h);
            return Err(e);
        }
        Ok(h)
    }
}

struct Wish {
    place: (isize, Option<isize>),
    r: RECT,
    answer: Sender<Result<isize>>,
}
/// Le fil qui tient les fenêtres du bureau. Il ne fait rien d'autre, donc il répond toujours à l'explorateur.
pub struct Host {
    ask: Sender<Wish>,
    thread: u32,
}
impl Host {
    pub fn start() -> Host {
        let (ask, asked) = channel::<Wish>();
        let (id, got) = channel();
        std::thread::spawn(move || unsafe {
            let mut m = MSG::default();
            // Crée la file de messages avant de donner son numéro.
            let _ = PeekMessageW(&mut m, None, WM_USER, WM_USER, PM_NOREMOVE);
            let _ = id.send(GetCurrentThreadId());
            while GetMessageW(&mut m, None, 0, 0).as_bool() {
                if m.hwnd.is_invalid() && m.message == MAKE {
                    while let Ok(w) = asked.try_recv() {
                        let place = Place { host: HWND(w.place.0 as *mut _), icons: w.place.1.map(|i| HWND(i as *mut _)) };
                        let _ = w.answer.send(window(place, w.r).map(|h| h.0 as isize));
                    }
                }
                DispatchMessageW(&m);
            }
        });
        Host { ask, thread: got.recv().unwrap_or(0) }
    }
    pub fn open(&self, place: Place, r: RECT) -> Result<HWND> {
        let (answer, got) = channel();
        self.ask.send(Wish { place: (place.host.0 as isize, place.icons.map(|i| i.0 as isize)), r, answer }).ok().context("fenêtres arrêtées")?;
        unsafe { PostThreadMessageW(self.thread, MAKE, WPARAM(0), LPARAM(0))? };
        Ok(HWND(got.recv_timeout(Duration::from_secs(5)).context("l'explorateur ne répond pas")?? as *mut _))
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        // En s'arrêtant, ce fil emporte ses fenêtres.
        unsafe {
            let _ = PostThreadMessageW(self.thread, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

//! Ce qu'il y a derrière une fenêtre de verre : une photo de cet endroit de l'écran, déjà floue.
use crate::menu::flou;
use eframe::egui::ColorImage;
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;

/// Photographie cet endroit, en petit : le verre en fera un flou. `soft` : son étendue.
pub fn behind(r: RECT, soft: i32) -> ColorImage {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let (sw, sh) = ((w / flou::LESS).max(1), (h / flou::LESS).max(1));
    let mut px = vec![0u8; (sw * sh * 4) as usize];
    unsafe {
        let dc = GetDC(None);
        let mem = CreateCompatibleDC(Some(dc));
        let bmp = CreateCompatibleBitmap(dc, sw, sh);
        let old = SelectObject(mem, bmp.into());
        SetStretchBltMode(mem, HALFTONE);
        let _ = StretchBlt(mem, 0, 0, sw, sh, Some(dc), r.left, r.top, w, h, SRCCOPY);
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: 40, biWidth: sw, biHeight: -sh, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        GetDIBits(mem, bmp, 0, sh as u32, Some(px.as_mut_ptr() as *mut _), &mut bi, DIB_RGB_COLORS);
        SelectObject(mem, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
        ReleaseDC(None, dc);
    }
    px.chunks_exact_mut(4).for_each(|p| p.swap(0, 2));
    flou::blur(sw as usize, sh as usize, &px, soft)
}

/// Photographie d'avance, sur un fil à part : pendant ce temps, la fenêtre peut déjà prendre les touches.
pub struct Camera {
    ask: Sender<(RECT, i32, Instant)>,
    got: Receiver<(Instant, ColorImage)>,
    /// La dernière photo demandée : de quel endroit, et quand.
    wanted: Option<(RECT, Instant)>,
}
impl Camera {
    pub fn new() -> Camera {
        let ((ask, asked), (give, got)) = (channel::<(RECT, i32, Instant)>(), channel());
        std::thread::spawn(move || {
            while let Ok((r, soft, when)) = asked.recv() {
                if give.send((when, behind(r, soft))).is_err() {
                    return;
                }
            }
        });
        Camera { ask, got, wanted: None }
    }
    pub fn shoot(&mut self, r: RECT, soft: i32) {
        // Celles qui n'ont pas servi ne restent pas en mémoire.
        while self.got.try_recv().is_ok() {}
        let now = Instant::now();
        self.wanted = self.ask.send((r, soft, now)).is_ok().then_some((r, now));
    }
    /// La photo de cet endroit, si elle vient d'être prise, ou si elle arrive.
    pub fn take(&mut self, r: RECT) -> Option<ColorImage> {
        let (_, when) = self.wanted.take().filter(|(p, when)| *p == r && when.elapsed() < Duration::from_millis(600))?;
        loop {
            // Les précédentes n'ont pas servi : elles s'en vont.
            let (t, i) = self.got.recv_timeout(Duration::from_millis(400)).ok()?;
            if t == when {
                return Some(i);
            }
        }
    }
}

//! Le verre du menu, dessiné comme la fenêtre de GlassDesk, par-dessus le flou de Windows.
#![cfg(windows)]
use eframe::egui::{self, pos2, vec2, Align2, Color32, CornerRadius, FontId, Rect, Stroke, StrokeKind};
use eframe::{egui_wgpu, wgpu};
use std::time::Instant;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::UI::Controls::MARGINS;
use windows::Win32::UI::WindowsAndMessaging::FindWindowW;

struct App {
    t: Instant,
    ready: bool,
    frames: u32,
}

impl eframe::App for App {
    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        if !self.ready {
            self.ready = true;
            unsafe {
                if let Ok(h) = FindWindowW(None, windows::core::w!("Verre")) {
                    let set = |h: HWND, a: DWMWINDOWATTRIBUTE, v: i32| DwmSetWindowAttribute(h, a, &v as *const _ as *const _, 4);
                    println!("        sombre {:?}, flou {:?}, coins {:?}", set(h, DWMWA_USE_IMMERSIVE_DARK_MODE, 1), set(h, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW.0), set(h, DWMWA_WINDOW_CORNER_PREFERENCE, 2));
                    let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: -1, cxRightWidth: -1, cyTopHeight: -1, cyBottomHeight: -1 });
                }
            }
            println!("        première image en {:.0?}", self.t.elapsed());
        }
        self.frames += 1;
        let p = ui.painter();
        let r = ui.max_rect().shrink(1.0);
        p.rect_filled(r, CornerRadius::same(8), Color32::from_black_alpha(70));
        p.rect_filled(r, CornerRadius::same(8), Color32::from_rgba_unmultiplied(255, 255, 255, 10));
        p.rect_stroke(r, CornerRadius::same(8), Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 255, 255, 70)), StrokeKind::Inside);
        p.text(r.min + vec2(28.0, 34.0), Align2::LEFT_CENTER, "Menu en verre", FontId::proportional(22.0), Color32::WHITE);
        for i in 0..18 {
            let at = r.min + vec2(28.0 + (i % 6) as f32 * 92.0, 80.0 + (i / 6) as f32 * 92.0);
            p.rect_filled(Rect::from_min_size(at, vec2(76.0, 76.0)), CornerRadius::same(14), Color32::from_rgba_unmultiplied(255, 255, 255, 22));
        }
        p.circle_filled(pos2(r.right() - 60.0, r.bottom() - 60.0), 22.0, Color32::from_rgba_unmultiplied(255, 255, 255, 200));
        ui.ctx().request_repaint();
        if self.t.elapsed().as_secs() == 5 && self.frames > 0 {
            println!("        {} images en 5 s", self.frames);
            self.frames = 0;
        }
    }
}

fn main() {
    let mut setup = egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    // Une surface que Windows accepte de mélanger à ce qu'il y a derrière.
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    setup.instance_descriptor.backend_options.dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default().with_inner_size([600.0, 420.0]).with_position([60.0, 60.0]).with_decorations(false).with_transparent(true).with_always_on_top(),
        wgpu_options: egui_wgpu::WgpuConfiguration { wgpu_setup: egui_wgpu::WgpuSetup::CreateNew(setup), ..Default::default() },
        ..Default::default()
    };
    let t = Instant::now();
    if let Err(e) = eframe::run_native("Verre", options, Box::new(move |_| Ok(Box::new(App { t, ready: false, frames: 0 })))) {
        println!("        verre impossible : {e}");
    }
}

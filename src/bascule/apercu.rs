//! Alt + Tab sur la machine de développement, avec de fausses fenêtres, pour le regarder et le régler.
use super::*;

struct Preview {
    b: Bascule,
    wall: TextureHandle,
    views: Vec<TextureHandle>,
    at: Option<Pos2>,
}

/// `what` : le nombre de fenêtres, celle qui est choisie, et où est la souris : « 6,1 » ou « 6,1,300,200 ».
pub fn run(what: &str) {
    let n: Vec<f32> = what.split(',').filter_map(|v| v.parse().ok()).collect();
    let (count, chosen) = (n.first().copied().unwrap_or(6.0) as usize, n.get(1).copied().unwrap_or(1.0) as usize);
    let folder = std::path::PathBuf::from(std::env::var("GLASSDESK_IMAGES").unwrap_or_default());
    let read = |n: &str| image::open(folder.join(n)).ok().map(|i| i.into_rgba8());
    let color = |i: image::RgbaImage| ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i);
    let names = [("Discord", "#général – Discord", (1280.0, 800.0)), ("Brave", "Vidéo : tour de Paris en McLaren - YouTube - Brave", (1920.0, 1040.0)), ("Spotify", "Kavinsky – Nightcall", (1100.0, 720.0)), ("Steam", "Steam", (1280.0, 860.0)), ("Explorateur de fichiers", "Téléchargements", (980.0, 640.0)), ("Bloc-notes", "notes.txt – Bloc-notes", (620.0, 700.0)), ("Calculatrice", "Calculatrice", (330.0, 520.0)), ("OBS Studio", "OBS Studio 32 – Profil : jeux", (1500.0, 900.0)), ("Paramètres", "Paramètres", (1200.0, 800.0)), ("Photos", "vacances.jpg – Photos", (1400.0, 900.0))];
    let windows: Vec<Opened> = (0..count).map(|i| {
        let (icon, name, size) = names[i % names.len()];
        Opened { id: i as isize, name: name.into(), icon: read(&format!("{icon}.png")).map(color).map(Arc::new), size: size.into() }
    }).collect();
    let mut b = Bascule::default();
    b.open(windows);
    b.fit(vec2(1650.0, 860.0));
    b.chosen = chosen.min(count.saturating_sub(1));
    let size = b.layout.size + vec2(2.0 * AROUND, 2.0 * AROUND);
    let wall = read("fond.png").unwrap_or_else(|| image::RgbaImage::from_pixel(1920, 1080, image::Rgba([40, 44, 52, 255])));
    let (w, h) = (size.x as u32, size.y as u32);
    let part = image::imageops::crop_imm(&wall, (wall.width().saturating_sub(w)) / 2, (wall.height().saturating_sub(h)) / 2, w.min(wall.width()), h.min(wall.height())).to_image();
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size(size).with_position([0.0, 0.0]).with_decorations(false), ..Default::default() };
    let r = eframe::run_native("Bascule", options, Box::new(move |cc| {
        crate::ui::style(&cc.egui_ctx);
        let less = crate::menu::flou::LESS as u32;
        let small = image::imageops::resize(&part, w / less, h / less, image::imageops::FilterType::Triangle);
        let back = crate::menu::flou::blur((w / less) as usize, (h / less) as usize, &small, 5);
        b.back = Some(cc.egui_ctx.load_texture("derrière", back, TextureOptions::LINEAR));
        let wall = cc.egui_ctx.load_texture("fond", ColorImage::from_rgba_unmultiplied([part.width() as usize, part.height() as usize], &part), TextureOptions::LINEAR);
        let views = crate::fonds::SCENES.iter().map(|s| {
            let i = image::load_from_memory(s.still).unwrap().into_rgba8();
            cc.egui_ctx.load_texture(s.id, ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i), TextureOptions::LINEAR)
        }).collect();
        Ok(Box::new(Preview { b, wall, views, at: n.get(2).zip(n.get(3)).map(|(x, y)| pos2(*x, *y)) }))
    }));
    if let Err(e) = r {
        println!("{e}");
    }
}
impl eframe::App for Preview {
    fn raw_input_hook(&mut self, _: &egui::Context, i: &mut egui::RawInput) {
        if let Some(p) = self.at {
            i.events.push(egui::Event::PointerMoved(p));
        }
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        ui.painter().image(self.wall.id(), ui.max_rect(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let views = self.views.clone();
        self.b.show(ui, 1.0, |p, i, r, round| {
            let t = &views[i % views.len()];
            p.add(egui::epaint::RectShape::filled(r, round, Color32::WHITE).with_texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
        });
        ui.ctx().request_repaint();
    }
}

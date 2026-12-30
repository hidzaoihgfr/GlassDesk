//! Le menu sur la machine de développement, avec de fausses applications, pour le regarder et le régler.
use super::temps::Now;
use super::*;
use eframe::egui::Modifiers;

struct Preview {
    menu: Menu,
    stock: Stock,
    wall: TextureHandle,
    wanted: String,
    frame: u32,
}

/// Un faux disque, où chercher.
fn found(typed: &str) -> More {
    let all = [
        (Kind::Program, "HWiNFO64", "D: › Outils › HWiNFO", 0), (Kind::Program, "rufus-4.6p", "Téléchargements", 1), (Kind::Program, "Rufus", "Bureau", 0), (Kind::Program, "Blender Portable", "D: › Outils › Blender 4.2", 1), (Kind::Program, "blender-launcher", "Programmes › Blender Foundation", 7),
        (Kind::Folder, "Blender 4.2", "D: › Outils", 5), (Kind::Folder, "Factures", "Documents", 5), (Kind::File, "Facture EDF décembre.pdf", "Documents › Factures", 5), (Kind::File, "facture-casque.pdf", "Téléchargements", 5), (Kind::File, "Facture box.pdf", "Documents › Factures", 6), (Kind::File, "cube blender.blend", "Documents › 3D", 8),
    ];
    let t = recherche::plain(typed);
    let found = all.iter().filter(|a| !t.is_empty() && recherche::plain(a.1).contains(&t)).map(|(kind, name, place, score)| Thing { app: App::new(format!("/faux/{name}"), name.to_string(), None), kind: *kind, place: place.to_string(), score: *score }).collect();
    More { asked: typed.trim().into(), found }
}

/// `what` : ce que la photo doit montrer.
pub fn run(what: &str) {
    let folder = std::path::PathBuf::from(std::env::var("GLASSDESK_IMAGES").unwrap_or_default());
    let read = |n: &str| image::open(folder.join(n)).ok().map(|i| i.into_rgba8());
    let names = ["Discord", "Brave", "Spotify", "Steam", "Explorateur de fichiers", "Claude", "Pulse", "Écho", "GlassDesk", "MHUR Live", "Xbox", "OBS Studio", "Paramètres", "Photos", "Calculatrice", "Bloc-notes", "Microsoft Store", "Outil Capture"];
    let more = ["Adobe Photoshop 2026", "Alarmes et horloge", "Blender 5.0", "Caméra", "Cartes", "Clipchamp", "Courrier", "Enregistreur vocal", "Epic Games Launcher", "Firefox", "Git Bash", "Gestionnaire des tâches", "GIMP", "Lecteur multimédia", "LibreOffice", "Météo", "Microsoft Edge", "NVIDIA App", "Notepad++", "Paint", "PowerShell", "Rockstar Games", "Sécurité Windows", "Solitaire", "Terminal", "Visual Studio Code", "VLC media player", "WhatsApp", "Windows Update", "7-Zip File Manager"];
    let color = |i: image::RgbaImage| Arc::new(ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i));
    let mut apps: Vec<App> = names.iter().chain(&more).map(|n| App::new(n.to_string(), n.to_string(), read(&format!("{n}.png")).map(color))).collect();
    apps.sort_by(|a, b| a.plain.cmp(&b.plain));
    let now = 1_798_214_460;
    let stock = Stock {
        apps,
        pins: names.iter().take(if what.starts_with("plein") { 18 } else { 16 }).chain(if what == "plein2" { &more[..9] } else { &[] }).map(|n| n.to_string()).collect(),
        recent: [("Discord", 120), ("Brave", 480), ("Steam", 3900), ("Bloc-notes", 7 * 3600), ("Photos", 90000)].map(|(n, t)| (n.to_string(), now - t)).to_vec(),
        song: (what != "sans-musique").then(|| Song { title: "Nightcall".into(), artist: "Kavinsky".into(), playing: true, can: [true; 3], cover: read("pochette.png").map(color) }),
        sleep: true,
        offline: false,
        city: (what != "sans-ville").then(|| "Lyon".into()),
        towns: Some(Towns { asked: "lyo".into(), found: Some(vec![("Lyon", "Auvergne-Rhône-Alpes, France"), ("Lyons", "Géorgie, États-Unis"), ("Lyon", "Mississippi, États-Unis")].into_iter().map(|(n, p)| (City { name: n.into(), latitude: 0.0, longitude: 0.0 }, p.into())).collect()) }),
        wide: true,
        looking: what.starts_with("cherche-tot"),
        more: found(what.split_once(':').map_or("", |w| w.1)),
        extra: vec![],
        weather: (what != "sans-ville").then_some(Weather { degrees: 8, low: 0, high: 11, sky: if what == "ciels" { meteo::Sky::Rain } else { meteo::Sky::Few }, day: true, words: "éclaircies" }),
    };
    let wanted = what.to_string();
    let wall = read(if what == "clair" { "clair.png" } else { "fond.png" }).unwrap_or_else(|| image::RgbaImage::from_pixel(1920, 1080, image::Rgba([40, 44, 52, 255])));
    let size = SIZE + vec2(2.0 * AROUND, AROUND + GAP);
    let options = eframe::NativeOptions { viewport: egui::ViewportBuilder::default().with_inner_size(size).with_position([0.0, 0.0]).with_decorations(false), ..Default::default() };
    let r = eframe::run_native("Menu", options, Box::new(move |cc| {
        crate::ui::style(&cc.egui_ctx);
        // La fenêtre du menu : au milieu, juste au-dessus de la barre.
        let (w, h) = (size.x as u32, size.y as u32);
        let part = image::imageops::crop_imm(&wall, (1920 - w) / 2, 1080 - 48 - h, w, h).to_image();
        let small = image::imageops::resize(&part, w / flou::LESS as u32, h / flou::LESS as u32, image::imageops::FilterType::Triangle);
        let back = flou::blur(small.width() as usize, small.height() as usize, &small, 5);
        let mut menu = Menu::default();
        menu.back = Some(cc.egui_ctx.load_texture("derrière", back, TextureOptions::LINEAR));
        let wall = cc.egui_ctx.load_texture("fond", ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &part), TextureOptions::LINEAR);
        Ok(Box::new(Preview { menu, stock, wall, wanted, frame: 0 }))
    }));
    if let Err(e) = r {
        println!("{e}");
    }
}

impl eframe::App for Preview {
    fn raw_input_hook(&mut self, _: &Context, raw: &mut egui::RawInput) {
        // Les gestes de la photo demandée.
        let at = |x: f32, y: f32| pos2(AROUND + x, AROUND + y);
        let button = |p: Pos2, b: egui::PointerButton, pressed: bool| Event::PointerButton { pos: p, button: b, pressed, modifiers: Modifiers::NONE };
        let (name, more) = self.wanted.split_once(':').unwrap_or((&self.wanted, ""));
        let f = self.frame;
        raw.events.retain(|e| !matches!(e, Event::PointerMoved(_) | Event::PointerGone | Event::MouseMoved(_)));
        let mut add = |e: Event| raw.events.push(e);
        match name {
            "cherche" | "cherche-tot" if f == 3 => add(Event::Text(more.into())),
            "toutes" if f == 3 => add(Event::Key { key: Key::Tab, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }),
            "clic" => {
                let p = at(276.0, 252.0);
                match f {
                    2 => add(Event::PointerMoved(p)),
                    4 => add(button(p, egui::PointerButton::Secondary, true)),
                    5 => add(button(p, egui::PointerButton::Secondary, false)),
                    9 => add(Event::PointerMoved(p + vec2(60.0, 26.0))),
                    _ => {}
                }
            }
            "eteindre" => {
                let p = at(603.0, 530.0);
                match f {
                    2 => add(Event::PointerMoved(p)),
                    4 => add(button(p, egui::PointerButton::Primary, true)),
                    5 => add(button(p, egui::PointerButton::Primary, false)),
                    9 => add(Event::PointerMoved(at(540.0, 445.0))),
                    _ => {}
                }
            }
            "glisse" => match f {
                2 => add(Event::PointerMoved(at(70.0, 160.0))),
                4 => add(button(at(70.0, 160.0), egui::PointerButton::Primary, true)),
                5..=30 => add(Event::PointerMoved(at(70.0 + (f - 4) as f32 * 11.0, 160.0 + (f - 4) as f32 * 3.4))),
                _ => {}
            },
            "ville" => {
                let p = at(190.0, 530.0);
                match f {
                    2 => add(Event::PointerMoved(p)),
                    4 => add(button(p, egui::PointerButton::Primary, true)),
                    5 => add(button(p, egui::PointerButton::Primary, false)),
                    9 if !more.is_empty() => add(Event::Text(more.into())),
                    _ => {}
                }
            }
            "meteo" if f == 2 => add(Event::PointerMoved(at(190.0, 530.0))),
            "repos" if f == 2 => add(Event::PointerMoved(at(491.0, 530.0))),
            "roule" if f == 2 || f > 3 && f < 8 => add(if f == 2 { Event::PointerMoved(at(300.0, 300.0)) } else { Event::MouseWheel { unit: egui::MouseWheelUnit::Line, source: egui::MouseWheelSource::Wheel, delta: vec2(0.0, -1.0), phase: egui::TouchPhase::Move, modifiers: Modifiers::NONE } }),
            "long" if f == 2 => add(Event::PointerMoved(at(470.0, 160.0))),
            "" | "clair" | "plein" | "plein2" | "sans-musique" | "sans-ville" | "ciels" if f == 2 => add(Event::PointerMoved(at(284.0, 252.0))),
            _ => {}
        }
        self.frame += 1;
    }
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        ui.painter().image(self.wall.id(), ui.max_rect(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        let now = Now { year: 2026, month: 12, day: 25, weekday: 5, hour: 16, minute: 1, unix: 1_798_214_460 };
        let acts = self.menu.show(ui, &self.stock, &now, 1.0);
        for a in &acts {
            println!("{a:?}");
            if let Act::Pins(p) = a {
                self.stock.pins = p.clone();
            }
        }
        ui.ctx().request_repaint();
    }
}

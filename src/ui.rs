//! La fenêtre de GlassDesk : un écran en miniature, où l'on clique sur ce qu'on veut changer, le fond ou la barre.
use crate::app::{sum, Bar, Shared, Shown, Status};
use crate::config::{Choice, Look, Mine};
use crate::fonds::{self, SCENES};
use crate::systeme::{self as system, Desk};
use crate::verre;
use crate::Order;
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextureHandle, TextureId, Ui};
use parking_lot::Mutex;
use std::cell::Cell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;
use std::time::{Duration, Instant};

const BACK: Color32 = Color32::from_rgb(8, 9, 11);
/// Texte sur le verre blanc.
const INK: Color32 = Color32::from_rgb(10, 11, 14);
const LINE: Color32 = Color32::from_rgb(44, 45, 50);
pub const TEXT: Color32 = Color32::from_rgb(244, 245, 247);
const SOFT: Color32 = Color32::from_rgb(160, 162, 168);
const WARN: Color32 = Color32::from_rgb(255, 210, 122);

/// Ce que l'on est en train de changer.
#[derive(Clone, Copy, PartialEq)]
enum Zone {
    Wall,
    Bar,
    Settings,
}
/// Les trois sortes de fonds.
#[derive(Clone, Copy, PartialEq)]
enum Shelf {
    Scenes,
    Find,
    Mine,
}

enum Still {
    Coming(Receiver<Option<egui::ColorImage>>),
    Ready(TextureHandle),
    Broken,
}

struct App<'a> {
    desk: Arc<Desk>,
    shared: Arc<Shared>,
    zone: Zone,
    shelf: Shelf,
    /// Rien n'a encore été touché : l'écran miniature explique à quoi il sert.
    new: bool,
    images: HashMap<String, Option<TextureHandle>>,
    /// Les écrans, et quand on les a comptés.
    screens: (Vec<Shown>, Instant),
    /// Celui dont on change le fond. `None` : tous.
    target: Option<String>,
    /// Le fond de chaque écran, en direct.
    live: HashMap<String, (u64, TextureHandle)>,
    paper: Option<Receiver<egui::ColorImage>>,
    picking: Option<Receiver<Vec<PathBuf>>>,
    adding: Vec<Receiver<Result<Mine, String>>>,
    /// Vidéos trouvées dans les téléchargements, et quand on a regardé.
    found: (Vec<PathBuf>, Option<Instant>),
    /// Leurs images, préparées à côté. Vide : fichier illisible, ou pas encore complet.
    stills: HashMap<(PathBuf, u64), Still>,
    asked: String,
    /// Un fond à retirer attend une confirmation.
    asking: Option<(String, Instant)>,
    note: Option<String>,
    starts: bool,
    rival: (bool, Instant),
    orders: &'a Receiver<Order>,
    /// Ce qui a fermé la fenêtre, si ce n'est pas l'utilisateur.
    left: &'a Cell<Option<Order>>,
    #[cfg(windows)]
    dressed: bool,
}

/// Fenêtre ouverte, à réveiller quand une demande arrive d'ailleurs.
static OPEN: Mutex<Option<egui::Context>> = Mutex::new(None);

/// Réveille la fenêtre, si elle est ouverte.
pub fn wake() {
    if let Some(c) = &*OPEN.lock() {
        c.request_repaint();
    }
}

pub fn is_open() -> bool {
    OPEN.lock().is_some()
}

/// Affiche la fenêtre, jusqu'à ce qu'elle soit fermée. Renvoie la demande qui l'a fermée, s'il y en a une.
pub fn run(desk: Arc<Desk>, orders: &Receiver<Order>) -> Option<Order> {
    let left = Cell::new(None);
    let l = &left;
    let viewport = egui::ViewportBuilder::default().with_title("GlassDesk").with_inner_size([800.0, 690.0]).with_min_inner_size([700.0, 640.0]).with_icon(icon()).with_drag_and_drop(true);
    let options = eframe::NativeOptions { viewport, centered: true, ..Default::default() };
    let r = eframe::run_native(
        "GlassDesk",
        options,
        Box::new(move |cc| {
            style(&cc.egui_ctx);
            *OPEN.lock() = Some(cc.egui_ctx.clone());
            Ok(Box::new(App::new(desk, orders, l)))
        }),
    );
    *OPEN.lock() = None;
    if let Err(e) = r {
        crate::journal!("la fenêtre n'a pas pu s'ouvrir : {e}");
    }
    left.get()
}

/// Interrupteur, avec son explication.
fn switch(ui: &mut Ui, on: &mut bool, title: &str, text: &str) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        let (r, resp) = ui.allocate_exact_size(vec2(38.0, 22.0), Sense::click());
        if resp.clicked() {
            *on = !*on;
            changed = true;
        }
        let how = ui.ctx().animate_bool(resp.id, *on);
        ui.painter().rect_filled(r, CornerRadius::same(11), verre::white(0.10 + 0.84 * how));
        ui.painter().add(verre::rim(r, 11.0, 1.0));
        ui.painter().circle_filled(pos2(egui::lerp(r.left() + 11.0..=r.right() - 11.0, how), r.center().y), 7.5, SOFT.lerp_to_gamma(INK, how));
        resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        ui.add_space(4.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(title).size(14.5));
            ui.label(RichText::new(text).color(SOFT).size(12.5));
        });
    });
    changed
}

fn icon() -> egui::IconData {
    eframe::icon_data::from_png_bytes(include_bytes!("../icone/glassdesk.png")).unwrap_or_default()
}

/// Les polices et les couleurs de toutes les fenêtres.
pub fn style(ctx: &egui::Context) {
    ctx.set_fonts(crate::polices::all());
    ctx.set_theme(egui::Theme::Dark);
    // Un bouton pressé longtemps compte quand même, comme partout dans Windows.
    ctx.options_mut(|o| o.input_options.max_click_duration = f64::INFINITY);
    ctx.global_style_mut(|s| {
        let v = &mut s.visuals;
        (v.panel_fill, v.window_fill) = (BACK, BACK);
        v.override_text_color = Some(TEXT);
        v.extreme_bg_color = Color32::from_rgb(16, 17, 20);
        v.selection.bg_fill = verre::white(0.25);
        v.selection.stroke = Stroke::new(1.0, TEXT);
        for w in [&mut v.widgets.inactive, &mut v.widgets.hovered, &mut v.widgets.active, &mut v.widgets.noninteractive, &mut v.widgets.open] {
            w.corner_radius = CornerRadius::same(10);
        }
        v.widgets.inactive.bg_stroke = Stroke::new(1.0, LINE);
        v.widgets.hovered.bg_stroke = Stroke::new(1.0, SOFT);
        s.spacing.item_spacing = vec2(10.0, 10.0);
        s.spacing.button_padding = vec2(16.0, 9.0);
        for (k, size) in [(egui::TextStyle::Body, 14.5), (egui::TextStyle::Button, 14.5), (egui::TextStyle::Small, 12.0), (egui::TextStyle::Heading, 26.0)] {
            s.text_styles.insert(k, FontId::proportional(size));
        }
    });
}

fn bold(t: impl Into<String>, size: f32) -> RichText {
    RichText::new(t).font(FontId::new(size, FontFamily::Name("gras".into())))
}
fn soft(t: impl Into<String>) -> RichText {
    RichText::new(t).color(SOFT).size(13.5)
}

/// Bouton de verre : blanc pour l'action principale, sombre pour les autres.
fn pill(ui: &mut Ui, text: &str, bright: bool, on: bool) -> bool {
    let color = if bright { INK } else { TEXT };
    let g = ui.painter().layout_no_wrap(text.into(), FontId::new(14.5, FontFamily::Name("gras".into())), color);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 36.0, 36.0), if on { Sense::click() } else { Sense::hover() });
    let how = ui.ctx().animate_bool(resp.id, on && (resp.hovered() || resp.has_focus()));
    let r = if resp.is_pointer_button_down_on() { r.shrink(1.0) } else { r };
    let dim = if on { 1.0 } else { 0.4 };
    ui.painter().extend(if bright { verre::bright(r, how, dim) } else { verre::dark(r, how, dim) });
    ui.painter().galley(r.center() - g.size() / 2.0, g, color);
    on && resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}
fn primary(ui: &mut Ui, text: &str, on: bool) -> bool {
    pill(ui, text, true, on)
}
fn link(ui: &mut Ui, text: &str) -> bool {
    ui.add(egui::Label::new(RichText::new(text).color(SOFT).size(12.5).underline()).sense(Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Réglage de 0 à 100. `true` : il vient de changer.
fn slider(ui: &mut Ui, value: &mut u8, width: f32) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(width, 24.0), Sense::click_and_drag());
    let before = *value;
    let (a, b) = (r.left() + 10.0, r.right() - 10.0);
    if let Some(p) = resp.interact_pointer_pos().filter(|_| resp.is_pointer_button_down_on() || resp.dragged() || resp.clicked()) {
        *value = (((p.x - a) / (b - a)).clamp(0.0, 1.0) * 100.0).round() as u8;
    }
    let x = egui::lerp(a..=b, *value as f32 / 100.0);
    let how = ui.ctx().animate_bool(resp.id, resp.hovered() || resp.dragged());
    let p = ui.painter();
    let line = Rect::from_min_max(pos2(a - 4.0, r.center().y - 3.0), pos2(b + 4.0, r.center().y + 3.0));
    p.rect_filled(line, 3.0, verre::white(0.10));
    p.add(verre::rim(line, 3.0, 0.8));
    p.rect_filled(line.with_max_x(x), 3.0, verre::white(0.55 + 0.25 * how));
    p.extend(verre::bright(Rect::from_center_size(pos2(x, r.center().y), vec2(17.0, 17.0) * (1.0 + 0.12 * how)), how, 1.0));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    *value != before
}

/// Petit choix parmi plusieurs.
fn chip(ui: &mut Ui, text: &str, on: bool) -> bool {
    let g = ui.painter().layout_no_wrap(text.into(), FontId::new(13.5, FontFamily::Name("gras".into())), Color32::PLACEHOLDER);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 26.0, 30.0), Sense::click());
    let how = ui.ctx().animate_bool(resp.id, on || resp.hovered());
    if on || how > 0.0 {
        ui.painter().extend(verre::dark(r, if on { 1.0 } else { 0.0 }, if on { 1.0 } else { how * 0.7 }));
    }
    ui.painter().galley(r.center() - g.size() / 2.0, g, if on { TEXT } else { SOFT.lerp_to_gamma(TEXT, how) });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
}

/// Partie d'une image qui remplit ce cadre sans se déformer.
fn cover(image: egui::Vec2, r: Rect) -> Rect {
    let (i, s) = (image.x / image.y.max(1.0), r.width() / r.height().max(1.0));
    let k = if i > s { vec2(s / i, 1.0) } else { vec2(1.0, i / s) };
    Rect::from_center_size(pos2(0.5, 0.5), k)
}
fn picture(p: &egui::Painter, r: Rect, radius: impl Into<CornerRadius>, id: TextureId, part: Rect) {
    p.add(egui::epaint::RectShape::filled(r, radius, Color32::WHITE).with_texture(id, part));
}

/// Une barre des tâches en miniature.
fn small_bar(p: &egui::Painter, r: Rect, radius: CornerRadius, look: Look, veil: u8, (side, music): (bool, bool), clock: Option<&str>) {
    let k = r.height() / 22.0;
    match look {
        Look::Plain => drop(p.rect_filled(r, radius, Color32::from_rgb(30, 31, 34))),
        Look::Clear => drop(p.rect_filled(r, radius, Color32::from_black_alpha((veil as f32 * 2.55) as u8))),
        Look::Island => {
            let glass = |b: Rect| {
                p.rect_filled(b, 6.0 * k, Color32::from_black_alpha((95.0 + veil as f32 * 1.4) as u8));
                p.rect_filled(b, 6.0 * k, verre::white(0.13));
                p.add(verre::rim(b, 6.0 * k, 1.7));
            };
            // Le verre entoure les applications. À droite, une bulle pour les icônes et une autre pour l'heure ; à gauche, la musique.
            glass(Rect::from_center_size(r.center(), vec2(95.0 * k, 18.5 * k)));
            if side && clock.is_some() {
                let b = |from: f32, wide: f32| Rect::from_center_size(pos2(r.right() - (from + wide / 2.0) * k, r.center().y), vec2(wide * k, 18.5 * k));
                glass(b(3.0, 32.0));
                glass(b(37.5, 32.0));
                for i in 0..3 {
                    p.circle_filled(pos2(r.right() - (44.5 + 9.0 * i as f32) * k, r.center().y), 2.0 * k, verre::white(0.75));
                }
            }
            if music && clock.is_some() {
                let b = Rect::from_center_size(pos2(r.left() + 31.0 * k, r.center().y), vec2(56.0 * k, 18.5 * k));
                glass(b);
                // La pochette, le titre et l'artiste, la pause, puis l'avancée du morceau.
                for [x, y, w, h, round, light] in [
                    [3.0, 2.5, 12.0, 12.0, 3.0, 0.62],
                    [18.0, 4.8, 14.0, 2.0, 1.0, 0.85],
                    [18.0, 9.0, 10.0, 1.7, 0.8, 0.45],
                    [40.0, 5.0, 1.8, 6.5, 0.6, 0.95],
                    [43.4, 5.0, 1.8, 6.5, 0.6, 0.95],
                    [6.0, 15.9, 44.0, 1.0, 0.5, 0.25],
                    [6.0, 15.9, 19.0, 1.0, 0.5, 0.95],
                ] {
                    p.rect_filled(Rect::from_min_size(b.min + vec2(x, y) * k, vec2(w, h) * k), round * k, verre::white(light));
                }
            }
        }
        Look::Glass => {
            p.rect_filled(r, radius, Color32::from_black_alpha((40.0 + veil as f32 * 1.7) as u8));
            p.rect_filled(r, radius, verre::white(0.13 * (1.0 - veil as f32 / 140.0)));
        }
    }
    let size = 9.0 * k;
    let step = 15.0 * k;
    let left = r.center().x - step * 2.5;
    // Le bouton Démarrer, puis des applications.
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        p.rect_filled(Rect::from_center_size(pos2(left, r.center().y) + vec2(dx, dy) * size * 0.27, vec2(size, size) * 0.44), 0.6 * k, TEXT);
    }
    for i in 1..6 {
        p.rect_filled(Rect::from_center_size(pos2(left + step * i as f32, r.center().y), vec2(size, size)), 2.6 * k, verre::white([0.0, 0.80, 0.52, 0.68, 0.42, 0.60][i]));
    }
    if let Some(c) = clock {
        p.text(pos2(r.right() - 9.0 * k, r.center().y), Align2::RIGHT_CENTER, c, FontId::proportional(8.5 * k), TEXT);
    }
}

/// Texte à glisser dans une adresse.
fn encode(t: &str) -> String {
    t.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

/// L'image d'un fichier, préparée à côté : une vidéo prend parfois un instant à s'ouvrir.
fn prepare(f: &Path) -> Receiver<Option<egui::ColorImage>> {
    let (ok, got) = channel();
    let f = f.to_path_buf();
    std::thread::spawn(move || {
        let i = fonds::still(&f).ok().map(|i| {
            let i = image::DynamicImage::from(i).thumbnail(480, 480).into_rgba8();
            egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i)
        });
        let _ = ok.send(i);
        wake();
    });
    got
}

impl<'a> App<'a> {
    fn new(desk: Arc<Desk>, orders: &'a Receiver<Order>, left: &'a Cell<Option<Order>>) -> App<'a> {
        let shared = desk.shared.clone();
        let choice = shared.config.lock().choice.clone();
        let shelf = match choice {
            Some(Choice::Mine(_)) => Shelf::Mine,
            _ => Shelf::Scenes,
        };
        let demo = std::env::var("GLASSDESK_DEMO").unwrap_or_default();
        let zone = match demo.as_str() {
            "barre" => Zone::Bar,
            "reglages" => Zone::Settings,
            _ => Zone::Wall,
        };
        App {
            desk,
            shared,
            zone,
            shelf: if demo == "chercher" { Shelf::Find } else if demo == "moi" { Shelf::Mine } else { shelf },
            new: true,
            images: HashMap::new(),
            screens: (system::screens(), Instant::now()),
            target: if demo == "echo" { Some("echo".into()) } else { None },
            live: HashMap::new(),
            paper: Some(system::paper()),
            picking: None,
            adding: vec![],
            found: (vec![], None),
            stills: HashMap::new(),
            asked: String::new(),
            asking: None,
            note: None,
            starts: system::starts(),
            rival: (system::rival(), Instant::now()),
            orders,
            left,
            #[cfg(windows)]
            dressed: false,
        }
    }

    /// Les écrans dont on change le fond.
    fn aimed(&self) -> impl Iterator<Item = &Shown> {
        self.screens.0.iter().filter(|s| self.target.as_ref().is_none_or(|t| *t == s.key))
    }

    /// Le fond choisi pour ces écrans. `None` : ils n'ont pas tous le même.
    fn choice(&self) -> Option<Option<Choice>> {
        let c = self.shared.config.lock();
        let mut all = self.aimed().map(|s| c.on(&s.key, s.main));
        let first = all.next()?;
        all.all(|x| x == first).then_some(first)
    }

    fn choose(&mut self, c: Option<Choice>) {
        self.shared.config.lock().choose(self.target.as_deref(), c);
        self.note = None;
        self.desk.show();
    }

    /// L'image d'un fond, ouverte une seule fois.
    fn image(&mut self, ctx: &egui::Context, c: &Choice) -> Option<TextureHandle> {
        let key = format!("{c:?}");
        self.images
            .entry(key.clone())
            .or_insert_with(|| {
                let b = fonds::thumbnail(c)?;
                let i = image::load_from_memory(&b).ok()?.into_rgba8();
                let i = egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i);
                Some(ctx.load_texture(key, i, egui::TextureOptions::LINEAR))
            })
            .clone()
    }

    /// Ce que montre un écran miniature : le bureau en direct, sinon l'image du fond choisi, sinon celui de Windows.
    fn view(&mut self, ctx: &egui::Context, screen: &Shown) -> Option<TextureHandle> {
        if let Some(i) = self.paper.as_ref().and_then(|r| r.try_recv().ok()) {
            self.images.insert("windows".into(), Some(ctx.load_texture("windows", i, egui::TextureOptions::LINEAR)));
            self.paper = None;
        }
        let key = &screen.key;
        let c = self.shared.config.lock().on(key, screen.main);
        let Some(c) = c else {
            self.live.remove(key);
            return self.images.get("windows").cloned().flatten();
        };
        let seen = self.live.get(key).map(|(n, _)| *n).unwrap_or(0);
        if let Some((n, i)) = self.desk.mirror(key, seen) {
            match self.live.get_mut(key) {
                Some((k, t)) => {
                    *k = n;
                    t.set(i, egui::TextureOptions::LINEAR);
                }
                None => drop(self.live.insert(key.clone(), (n, ctx.load_texture(format!("direct {key}"), i, egui::TextureOptions::LINEAR)))),
            }
        }
        match self.live.get(key) {
            Some((_, t)) => Some(t.clone()),
            None => self.image(ctx, &c),
        }
    }

    fn add(&mut self, files: Vec<PathBuf>) {
        for f in files.into_iter().take(20) {
            // Déjà là : le choisir suffit.
            let old = fonds::known(&self.shared.config.lock().mine, &f);
            if let Some(m) = old {
                (self.zone, self.shelf, self.new) = (Zone::Wall, Shelf::Mine, false);
                self.choose(Some(Choice::Mine(m.file)));
                continue;
            }
            let (ok, got) = channel();
            std::thread::spawn(move || {
                let _ = ok.send(fonds::add(&f).map_err(|e| format!("{} : {e:#}", f.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default())));
                wake();
            });
            self.adding.push(got);
            (self.zone, self.shelf, self.note, self.new) = (Zone::Wall, Shelf::Mine, None, false);
        }
    }

    /// Ce qui s'est passé à côté depuis la dernière image.
    fn news(&mut self, ctx: &egui::Context) {
        if let Some(r) = &self.picking {
            if let Ok(v) = r.try_recv() {
                self.picking = None;
                self.add(v);
            }
        }
        let mut done = vec![];
        self.adding.retain(|r| match r.try_recv() {
            Ok(x) => {
                done.push(x);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for x in done {
            match x {
                Ok(m) => {
                    let c = Choice::Mine(m.file.clone());
                    {
                        let mut s = self.shared.config.lock();
                        s.mine.insert(0, m);
                        s.save();
                    }
                    self.choose(Some(c));
                }
                Err(e) => self.note = Some(e),
            }
        }
        let dropped: Vec<PathBuf> = ctx.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| !p.as_os_str().is_empty()).collect());
        if !dropped.is_empty() {
            self.add(dropped);
        }
        if self.rival.1.elapsed() > Duration::from_secs(3) {
            self.rival = (system::rival(), Instant::now());
        }
        if self.screens.1.elapsed() > Duration::from_secs(2) {
            self.screens = (system::screens(), Instant::now());
            // L'écran choisi vient d'être débranché.
            if self.target.as_ref().is_some_and(|t| self.screens.0.len() < 2 || !self.screens.0.iter().any(|s| s.key == *t)) {
                self.target = None;
            }
        }
    }

    // ---------------- Les écrans miniatures ----------------

    /// Tous les écrans, placés comme sur le vrai bureau.
    fn stage(&mut self, ui: &mut Ui) {
        const GAP: f32 = 40.0;
        let all = self.screens.0.clone();
        if all.is_empty() {
            return;
        }
        let [l, t, r, b] = all.iter().fold([f32::MAX, f32::MAX, f32::MIN, f32::MIN], |m, s| [m[0].min(s.at[0]), m[1].min(s.at[1]), m[2].max(s.at[0] + s.at[2]), m[3].max(s.at[1] + s.at[3])]);
        // Combien d'écrans tiennent entièrement à gauche, et au-dessus : autant d'espaces à laisser pour les cadres.
        let before = |s: &Shown| (all.iter().filter(|o| o.at[0] + o.at[2] <= s.at[0] + 1.0).count() as f32, all.iter().filter(|o| o.at[1] + o.at[3] <= s.at[1] + 1.0).count() as f32);
        let (cols, rows) = all.iter().map(before).fold((0.0f32, 0.0f32), |m, b| (m.0.max(b.0), m.1.max(b.1)));
        let many = all.len() > 1;
        let h = (ui.available_height() - if many { 372.0 } else { 330.0 }).clamp(170.0, 330.0);
        let k = ((ui.available_width() - 60.0 - GAP * cols) / (r - l)).min((h - GAP * rows) / (b - t));
        let (w, h) = ((r - l) * k + GAP * cols, (b - t) * k + GAP * rows);
        let (place, _) = ui.allocate_exact_size(vec2(ui.available_width(), h + 40.0), Sense::hover());
        let origin = pos2(place.center().x - w / 2.0, place.top() + 9.0);
        for s in &all {
            let (x, y) = before(s);
            let view = Rect::from_min_size(origin + vec2((s.at[0] - l) * k + GAP * x, (s.at[1] - t) * k + GAP * y), vec2(s.at[2], s.at[3]) * k);
            // Un écran posé sur un autre n'a pas de pied.
            let free = !all.iter().any(|o| o.at[1] >= s.at[1] + s.at[3] - 1.0 && o.at[0] < s.at[0] + s.at[2] && o.at[0] + o.at[2] > s.at[0]);
            self.one(ui, s, view, free, many);
        }
    }

    fn one(&mut self, ui: &mut Ui, s: &Shown, view: Rect, foot: bool, many: bool) {
        let ctx = ui.ctx().clone();
        let image = self.view(&ctx, s);
        let (look, veil, extra) = {
            let c = self.shared.config.lock();
            (c.look, c.veil, (c.side, c.music))
        };
        let body = view.expand(9.0);
        let p = ui.painter().clone();
        let c = body.center_bottom();
        if s.echo {
            // Un portable : son clavier, vu de face.
            let base = Rect::from_center_size(c + vec2(0.0, 7.0), vec2(body.width() + 34.0, 7.0));
            p.rect_filled(base, CornerRadius { nw: 1, ne: 1, sw: 5, se: 5 }, verre::white(0.11));
            p.add(verre::rim(base, 3.0, 1.0));
            p.rect_filled(Rect::from_center_size(base.center_top() + vec2(0.0, 1.2), vec2(46.0, 2.4)), 1.2, verre::white(0.16));
        } else if foot {
            p.add(egui::Shape::convex_polygon(vec![c + vec2(-24.0, 0.0), c + vec2(24.0, 0.0), c + vec2(30.0, 17.0), c + vec2(-30.0, 17.0)], verre::white(0.055), Stroke::NONE));
            let base = Rect::from_center_size(c + vec2(0.0, 19.0), vec2(118.0, 5.0));
            p.rect_filled(base, 2.5, verre::white(0.10));
            p.add(verre::rim(base, 2.5, 1.0));
        }
        p.extend(verre::panel(body, 20.0, 0.25));
        match &image {
            Some(t) => picture(&p, view, 12, t.id(), cover(t.resolution_vec2(), view)),
            None => drop(p.rect_filled(view, 12, Color32::from_rgb(17, 18, 22))),
        }
        let bar = if s.bar { view.with_min_y(view.bottom() - (view.height() * 0.085).max(18.0)) } else { view.with_min_y(view.bottom()) };
        let wall = view.with_max_y(bar.top());
        if s.main {
            // Quelques icônes, comme sur un vrai bureau.
            for i in 0..3 {
                let at = view.min + vec2(17.0, 17.0 + 21.0 * i as f32);
                p.rect_filled(Rect::from_center_size(at, vec2(10.0, 10.0)), 3, verre::white(0.62 - 0.14 * i as f32));
                p.rect_filled(Rect::from_center_size(at + vec2(0.0, 8.5), vec2(12.0, 1.6)), 0.8, verre::white(0.40));
            }
        }
        if s.bar {
            small_bar(&p, bar, CornerRadius { nw: 0, ne: 0, sw: 12, se: 12 }, look, veil, extra, Some(&system::clock()));
        }
        let low = if s.bar { 4 } else { 11 };
        for (zone, r, radius) in [(Zone::Wall, wall, CornerRadius { nw: 11, ne: 11, sw: low, se: low }), (Zone::Bar, bar, CornerRadius { nw: 4, ne: 4, sw: 11, se: 11 })] {
            if r.height() < 4.0 {
                continue;
            }
            let name = match zone {
                Zone::Bar => "Barre des tâches",
                _ if many => s.name.as_str(),
                _ => "Fond d'écran",
            };
            let resp = ui.interact(r, ui.scope_id().with((&s.key, zone == Zone::Bar)), Sense::click());
            let mine = self.zone == zone && (zone == Zone::Bar || self.target.as_ref().is_none_or(|t| *t == s.key));
            let on = ctx.animate_bool(resp.id.with("choisi"), mine);
            let over = ctx.animate_bool(resp.id.with("dessus"), resp.hovered());
            let k = (on * 0.85).max(over * 0.55);
            if k > 0.01 {
                p.rect_stroke(r.shrink(1.0), radius, Stroke::new(1.6, verre::white(k)), StrokeKind::Inside);
                p.rect_filled(r.shrink(2.0), radius, verre::white(0.05 * over));
            }
            // Le nom de ce qu'on va changer, au survol ou à la première visite.
            let room = zone == Zone::Wall || r.width() > 330.0;
            let say = over.max(if self.new { 1.0 } else { 0.0 });
            if say > 0.01 && room {
                let g = p.layout_no_wrap(name.into(), FontId::new(12.5, FontFamily::Name("gras".into())), TEXT.gamma_multiply(say));
                let at = if zone == Zone::Wall { r.center() } else { pos2(r.left() + g.size().x / 2.0 + 22.0, r.center().y) };
                if zone == Zone::Wall {
                    let b = Rect::from_center_size(at, g.size() + vec2(24.0, 12.0));
                    p.rect_filled(b, 14, Color32::from_black_alpha((150.0 * say) as u8));
                    p.add(verre::rim(b, 14.0, say));
                }
                p.galley(at - g.size() / 2.0, g, TEXT);
            }
            if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                (self.zone, self.new) = (zone, false);
                if zone == Zone::Wall && many {
                    self.target = Some(s.key.clone());
                }
            }
        }
    }

    /// Avec plusieurs écrans : lequel change ?
    fn aim(&mut self, ui: &mut Ui) {
        let all = self.screens.0.clone();
        if all.len() < 2 || self.zone != Zone::Wall {
            return;
        }
        let names: Vec<(Option<String>, &str)> = std::iter::once((None, if all.len() == 2 { "Les deux" } else { "Tous" })).chain(all.iter().map(|s| (Some(s.key.clone()), s.name.as_str()))).collect();
        let wide: f32 = names.iter().map(|(_, n)| ui.painter().layout_no_wrap(n.to_string(), FontId::new(13.5, FontFamily::Name("gras".into())), TEXT).size().x + 30.0).sum();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(((ui.available_width() - wide) / 2.0).max(0.0));
            for (k, n) in names {
                if chip(ui, n, self.target == k) {
                    (self.target, self.new) = (k, false);
                }
            }
        });
    }

    /// Une phrase sous l'écran : ce qui est montré, et ce qui ne va pas.
    fn line(&mut self, ui: &mut Ui) {
        let mut wrong = None;
        let text = if let Some(n) = &self.note {
            wrong = Some(n.clone());
            String::new()
        } else if self.new {
            if self.screens.0.len() > 1 { "Cliquez sur un écran pour lui choisir un fond, ou sur une barre pour la changer." } else { "Cliquez sur l'écran ou sur sa barre pour choisir quoi changer." }.into()
        } else {
            match (self.zone, sum(self.aimed().map(|s| self.desk.status(&s.key))), self.shared.bar.lock().clone()) {
                (Zone::Bar, _, Bar::Failed(e)) => {
                    wrong = Some(format!("La barre n'a pas pu être changée : {e}"));
                    String::new()
                }
                (Zone::Bar, _, Bar::Working) => "La barre se prépare…".into(),
                (Zone::Bar, _, Bar::Stale) => "Ce nouvel aspect demande de relancer la barre, une seule fois.".into(),
                (Zone::Bar, _, Bar::Plain) => "La barre de Windows, sans changement".into(),
                (Zone::Bar, _, Bar::Dressed) => "Votre barre des tâches".into(),
                (_, Status::Failed(e), _) => {
                    wrong = Some(e);
                    String::new()
                }
                (_, s, _) => {
                    let name = self.name();
                    match s {
                        Status::Paused(why) => format!("{name}, en pause : {why}"),
                        Status::Loading => format!("{name} s'ouvre…"),
                        _ => name,
                    }
                }
            }
        };
        ui.vertical_centered(|ui| match wrong {
            Some(w) => drop(ui.label(RichText::new(w).color(WARN).size(13.5))),
            None => drop(ui.label(soft(text))),
        });
    }

    fn name(&self) -> String {
        let Some(now) = self.choice() else { return "Un fond différent sur chaque écran".into() };
        let c = self.shared.config.lock();
        match &now {
            None => "Le fond de Windows".into(),
            Some(Choice::Scene(id)) => SCENES.iter().find(|s| s.id == id).map(|s| s.name.to_string()).unwrap_or_default(),
            Some(Choice::Mine(f)) => c.mine.iter().find(|m| m.file == *f).map(|m| m.name.clone()).unwrap_or_default(),
        }
    }

    // ---------------- Le fond ----------------

    /// La vignette d'un fond, et son nom.
    fn tile(&mut self, ui: &mut Ui, w: f32, c: Option<&Choice>, name: &str) -> (Response, Rect) {
        let ctx = ui.ctx().clone();
        let on = self.choice().is_some_and(|now| now.as_ref() == c);
        let key = c.map(|c| {
            self.image(&ctx, c);
            format!("{c:?}")
        });
        self.tile_of(ui, w, key.as_deref().or(Some("windows")), on, name, |_, _, _| {})
    }

    /// `over` dessine par-dessus.
    fn tile_of(&mut self, ui: &mut Ui, w: f32, key: Option<&str>, on: bool, name: &str, over: impl FnOnce(&egui::Painter, Rect, f32)) -> (Response, Rect) {
        let ctx = ui.ctx().clone();
        let h = w * 9.0 / 16.0;
        let (all, resp) = ui.allocate_exact_size(vec2(w, h + 23.0), Sense::click());
        let r = all.with_max_y(all.top() + h);
        let how = ctx.animate_bool(resp.id, resp.hovered());
        let lit = ctx.animate_bool(resp.id.with("choisi"), on);
        if !ui.is_rect_visible(all) {
            return (resp, r);
        }
        let p = ui.painter();
        let image = key.and_then(|k| self.images.get(k).cloned().flatten());
        let b = r.expand(1.5 * how);
        match image {
            Some(t) => picture(p, b, 12, t.id(), cover(t.resolution_vec2(), b).scale_from_center(1.0 - 0.04 * how)),
            None => p.extend(verre::panel(b, 12.0, how)),
        }
        p.add(verre::rim(b, 12.0, 0.8 + how + lit));
        over(p, b, how);
        if lit > 0.01 {
            p.rect_stroke(b, 12, Stroke::new(1.8, verre::white(0.92 * lit)), StrokeKind::Inside);
            let at = b.right_top() + vec2(-15.0, 15.0);
            p.circle_filled(at, 9.0 * lit, TEXT);
            p.line(vec![at + vec2(-3.6, 0.2), at + vec2(-1.0, 2.9), at + vec2(3.9, -2.7)], Stroke::new(1.7, INK.gamma_multiply(lit)));
        }
        let g = p.layout(name.into(), FontId::proportional(12.5), SOFT.lerp_to_gamma(TEXT, how.max(lit)), w + 400.0);
        p.with_clip_rect(all.expand(2.0)).galley(pos2(if g.size().x > w { r.left() } else { r.center().x - g.size().x / 2.0 }, r.bottom() + 5.0), g, TEXT);
        (resp.on_hover_cursor(egui::CursorIcon::PointingHand), b)
    }

    fn wall(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            for (s, t) in [(Shelf::Scenes, "Animés"), (Shelf::Find, "En ligne"), (Shelf::Mine, "À moi")] {
                if chip(ui, t, self.shelf == s) {
                    self.shelf = s;
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let busy = !self.adding.is_empty();
                if primary(ui, if busy { "Un instant…" } else { "Ajouter une vidéo" }, !busy && self.picking.is_none()) {
                    self.picking = Some(system::pick());
                }
            });
        });
        ui.add_space(4.0);
        if self.shelf == Shelf::Find {
            self.search(ui);
        }
        let gap = 13.0;
        // Le verre des vignettes déborde un peu quand on passe dessus.
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(3.0);
            let w = ((ui.available_width() - 12.0 - 3.0 * gap) / 4.0).floor();
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = vec2(gap, 9.0);
                match self.shelf {
                    Shelf::Scenes => {
                        if self.tile(ui, w, None, "Celui de Windows").0.clicked() {
                            self.choose(None);
                        }
                        for s in &SCENES {
                            let c = Choice::Scene(s.id.into());
                            if self.tile(ui, w, Some(&c), s.name).0.clicked() {
                                self.choose(Some(c));
                            }
                        }
                    }
                    Shelf::Find => self.found(ui, w),
                    Shelf::Mine => self.mine(ui, w),
                }
            });
        });
    }

    /// Cherche des vidéos sur un site qui en offre : il s'ouvre dans le navigateur.
    fn search(&mut self, ui: &mut Ui) {
        let mut go = None;
        ui.horizontal(|ui| {
            let button = ui.painter().layout_no_wrap("Chercher".into(), FontId::new(14.5, FontFamily::Name("gras".into())), TEXT).size().x + 36.0;
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - button - 10.0, 36.0), Sense::hover());
            ui.painter().extend(verre::dark(r, 0.0, 0.8));
            let edit = egui::TextEdit::singleline(&mut self.asked).hint_text(RichText::new("Voiture, ville la nuit, océan…").color(SOFT)).frame(egui::Frame::NONE).font(FontId::proportional(14.5));
            let e = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(17.0, 7.0))).layout(Layout::left_to_right(Align::Center))).add(edit.desired_width(f32::INFINITY));
            let enter = e.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if (primary(ui, "Chercher", true) || enter) && !self.asked.trim().is_empty() {
                go = Some(self.asked.trim().to_string());
            }
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            for t in ["McLaren", "Ville la nuit", "Espace", "Océan", "Forêt", "Néon"] {
                if chip(ui, t, false) {
                    go = Some(t.into());
                }
            }
        });
        if let Some(t) = go {
            self.asked = t.clone();
            system::open(&format!("https://www.pexels.com/fr-fr/chercher/videos/{}/", encode(&t)));
        }
    }

    /// Les vidéos tout juste téléchargées, à installer d'un clic.
    fn found(&mut self, ui: &mut Ui, w: f32) {
        if self.found.1.is_none_or(|t| t.elapsed() > Duration::from_secs(2)) {
            self.found = (system::downloads().map(|d| fonds::downloaded(&d)).unwrap_or_default(), Some(Instant::now()));
            ui.ctx().request_repaint_after(Duration::from_millis(2100));
        }
        let ctx = ui.ctx().clone();
        let mut shown = 0;
        for f in self.found.0.clone() {
            let size = std::fs::metadata(&f).map(|m| m.len()).unwrap_or(0);
            let still = self.stills.entry((f.clone(), size)).or_insert_with(|| Still::Coming(prepare(&f)));
            if let Still::Coming(r) = still {
                match r.try_recv() {
                    Ok(Some(i)) => *still = Still::Ready(ctx.load_texture(f.to_string_lossy(), i, egui::TextureOptions::LINEAR)),
                    Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => *still = Still::Broken,
                    Err(_) => {}
                }
            }
            let image = match still {
                Still::Ready(t) => Some(t.clone()),
                Still::Coming(_) => None,
                Still::Broken => continue,
            };
            shown += 1;
            let key = f.to_string_lossy().to_string();
            let wait = image.is_none();
            self.images.insert(key.clone(), image);
            let (resp, r) = self.tile_of(ui, w, Some(&key), false, &fonds::title(&f), |p, r, how| {
                let at = r.right_top() + vec2(-15.0, 15.0);
                p.circle_filled(at, 9.5, Color32::from_black_alpha(150));
                let s = Stroke::new(1.5, verre::white(0.75 + 0.25 * how));
                p.line_segment([at + vec2(-4.0, 0.0), at + vec2(4.0, 0.0)], s);
                p.line_segment([at + vec2(0.0, -4.0), at + vec2(0.0, 4.0)], s);
            });
            if wait {
                ui.put(Rect::from_center_size(r.center(), vec2(22.0, 22.0)), egui::Spinner::new().color(TEXT));
            }
            if resp.clicked() && !wait {
                self.add(vec![f]);
            }
        }
        if shown == 0 {
            ui.add_space(6.0);
            ui.label(soft("Le site s'ouvre dans votre navigateur. Téléchargez une vidéo : elle apparaît ici, prête à installer."));
        }
    }

    fn mine(&mut self, ui: &mut Ui, w: f32) {
        let all = self.shared.config.lock().mine.clone();
        if all.is_empty() && self.adding.is_empty() {
            ui.add_space(26.0);
            ui.vertical_centered(|ui| {
                ui.label(bold("Glissez une vidéo ici", 16.0));
                ui.label(soft("Les images et les GIF marchent aussi. GlassDesk garde sa copie."));
            });
            return;
        }
        if self.asking.as_ref().is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(4)) {
            self.asking = None;
        }
        for _ in &self.adding {
            let (r, _) = ui.allocate_exact_size(vec2(w, w * 9.0 / 16.0 + 23.0), Sense::hover());
            let b = r.with_max_y(r.bottom() - 23.0);
            ui.painter().extend(verre::panel(b, 12.0, 0.0));
            ui.put(Rect::from_center_size(b.center(), vec2(22.0, 22.0)), egui::Spinner::new().color(TEXT));
        }
        for m in all {
            let c = Choice::Mine(m.file.clone());
            let sure = self.asking.as_ref().is_some_and(|(f, _)| *f == m.file);
            let name = if sure { "Cliquez encore pour retirer".to_string() } else { m.name.clone() };
            let (resp, r) = self.tile(ui, w, Some(&c), &name);
            // La croix, seulement au survol.
            let at = r.left_top() + vec2(15.0, 15.0);
            let x = ui.interact(Rect::from_center_size(at, vec2(24.0, 24.0)), resp.id.with("croix"), Sense::click());
            let how = ui.ctx().animate_bool(x.id, resp.hovered() || x.hovered() || sure);
            if how > 0.01 {
                let p = ui.painter();
                p.circle_filled(at, 9.5, if sure { WARN } else { Color32::from_black_alpha((170.0 * how) as u8) });
                let s = Stroke::new(1.5, if sure { INK } else { verre::white(how * if x.hovered() { 1.0 } else { 0.8 }) });
                p.line_segment([at + vec2(-3.2, -3.2), at + vec2(3.2, 3.2)], s);
                p.line_segment([at + vec2(-3.2, 3.2), at + vec2(3.2, -3.2)], s);
            }
            if x.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                if sure {
                    self.asking = None;
                    self.shared.config.lock().drop_mine(&m.file);
                    self.desk.show();
                    fonds::remove(&m);
                } else {
                    self.asking = Some((m.file.clone(), Instant::now()));
                }
            } else if resp.clicked() {
                self.choose(Some(c));
            }
        }
    }

    // ---------------- La barre ----------------

    fn bar(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let main = self.screens.0.first().cloned();
        let image = main.and_then(|s| self.view(&ctx, &s));
        let (mut look, mut veil, mut side, mut grow, mut music, mut menu, mut tab, mut toasts, mut quick, mut folders, mut over, mut find) = {
            let c = self.shared.config.lock();
            (c.look, c.veil, c.side, c.grow, c.music, c.menu, c.tab, c.toasts, c.quick, c.folders, c.over, c.find)
        };
        let gap = 13.0;
        let w = (ui.available_width() - 3.0 * gap) / 4.0;
        let mut changed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for (l, name) in [(Look::Clear, "Transparente"), (Look::Island, "Îlot de verre"), (Look::Glass, "Verre dépoli"), (Look::Plain, "Celle de Windows")] {
                let (all, resp) = ui.allocate_exact_size(vec2(w, 100.0), Sense::click());
                let how = ctx.animate_bool(resp.id, resp.hovered());
                let lit = ctx.animate_bool(resp.id.with("choisi"), look == l);
                let r = all.with_max_y(all.bottom() - 23.0).expand(1.5 * how);
                let p = ui.painter();
                match &image {
                    Some(t) => {
                        let mut part = cover(t.resolution_vec2(), Rect::from_min_size(Pos2::ZERO, vec2(r.width(), r.width() / 1.78)));
                        part.min.y = part.max.y - part.height() * (r.height() * 1.78 / r.width());
                        picture(p, r, 12, t.id(), part);
                    }
                    None => drop(p.rect_filled(r, 12, Color32::from_rgb(40, 42, 48))),
                }
                small_bar(p, r.with_min_y(r.bottom() - 25.0), CornerRadius { nw: 0, ne: 0, sw: 12, se: 12 }, l, if look == l { veil } else { 0 }, (false, false), None);
                p.add(verre::rim(r, 12.0, 0.8 + how + lit));
                if lit > 0.01 {
                    p.rect_stroke(r, 12, Stroke::new(1.8, verre::white(0.92 * lit)), StrokeKind::Inside);
                }
                p.text(pos2(r.center().x, all.bottom() - 9.0), Align2::CENTER_CENTER, name, FontId::proportional(13.0), SOFT.lerp_to_gamma(TEXT, how.max(lit)));
                if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() && look != l {
                    (look, changed) = (l, true);
                }
            }
        });
        // Dans une petite fenêtre, ou avec un avertissement en plus, le reste défile.
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.add_space(4.0);
            if look != Look::Plain {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Assombrir").size(14.0));
                    let room = ui.available_width() - 60.0;
                    changed |= slider(ui, &mut veil, room);
                    ui.label(soft(format!("{veil} %")));
                });
            }
            ui.add_space(4.0);
            ui.columns(2, |c| {
                let island = look == Look::Island;
                if island {
                    let ui = &mut c[0];
                    changed |= switch(ui, &mut music, "La musique à gauche", "Elle apparaît quand vous écoutez quelque chose");
                    changed |= switch(ui, &mut side, "Du verre à droite aussi", "Une bulle pour les icônes, une autre pour l'heure");
                    changed |= switch(ui, &mut grow, "Icônes qui grossissent sous la souris", "Seulement celles de vos applications");
                }
                let ui = &mut c[island as usize];
                changed |= switch(ui, &mut menu, "Le menu Démarrer en verre", "Éteint, celui de Windows revient");
                if menu {
                    changed |= switch(ui, &mut find, "Sa recherche trouve tout", "Logiciels, fichiers et réglages. Les noms restent sur ce PC");
                }
                changed |= switch(ui, &mut tab, "Alt + Tab en verre", "Éteint, celui de Windows revient");
                if menu || tab {
                    changed |= switch(ui, &mut over, "Aussi par-dessus les jeux", "Éteint, rien n'est touché pendant un jeu");
                }
                // Côte à côte, au bout de chaque colonne.
                changed |= switch(&mut c[!island as usize], &mut folders, "Les dossiers en verre", "L'explorateur, quand Windows est en sombre");
                changed |= switch(&mut c[0], &mut quick, "Son et Wi-Fi en verre", "Le panneau qui s'ouvre à côté de l'heure");
                changed |= switch(&mut c[1], &mut toasts, "Notifications en verre", "Avec le panneau de l'heure, en bas à droite");
            });
            if changed {
                let mut c = self.shared.config.lock();
                (c.look, c.veil, c.side, c.grow, c.music, c.menu, c.tab, c.toasts, c.quick, c.folders, c.over, c.find) = (look, veil, side, grow, music, menu, tab, toasts, quick, folders, over, find);
                c.save();
                drop(c);
                self.desk.dress();
            }
            if self.rival.0 {
                ui.label(RichText::new("TranslucentTB est ouvert et change aussi la barre : fermez-le pour que GlassDesk soit seul.").color(WARN).size(13.5));
            }
            if matches!(&*self.shared.bar.lock(), Bar::Failed(_) | Bar::Stale) {
                ui.horizontal(|ui| {
                    if primary(ui, "Relancer la barre", true) {
                        system::restart_explorer();
                    }
                    ui.label(soft("La barre disparaît quelques secondes, et vos dossiers ouverts se ferment."));
                });
            }
        });
    }

    // ---------------- Les réglages ----------------

    fn settings(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 14.0;
        if switch(ui, &mut self.starts, "Démarrer avec Windows", "Sans fenêtre : la barre et le fond se mettent en place tout seuls") {
            if let Err(e) = system::set_starts(self.starts) {
                self.note = Some(format!("{e:#}"));
                self.starts = system::starts();
            }
        }
        let mut rest = self.shared.config.lock().rest;
        if switch(ui, &mut rest, "Écran de veille automatique", "Après 5 minutes sans toucher au PC. Jamais pendant un jeu ni une vidéo") {
            let mut c = self.shared.config.lock();
            c.rest = rest;
            c.save();
        }
        ui.label(soft("L'écran de veille se lance aussi depuis le menu Démarrer, à côté du bouton pour éteindre."));
        ui.label(soft("Le fond s'arrête tout seul pendant un jeu, ou quand vos fenêtres le cachent."));
        ui.with_layout(Layout::bottom_up(Align::LEFT), |ui| {
            ui.horizontal(|ui| {
                ui.label(soft(format!("Version {}", env!("CARGO_PKG_VERSION"))));
                if link(ui, "Journal") {
                    if let Some(p) = crate::journal::path() {
                        system::open(&p.to_string_lossy());
                    }
                }
                if link(ui, "Quitter GlassDesk") {
                    self.left.set(Some(Order::Quit));
                    ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                }
            });
        });
    }

    /// Après une mise à jour : ce qui a changé.
    fn fresh(&mut self, ui: &mut Ui) -> bool {
        let v = env!("CARGO_PKG_VERSION");
        let all = crate::maj::news(&self.shared.config.lock().news, v);
        if all.is_empty() {
            return false;
        }
        // Le bouton reste toujours en vue.
        egui::ScrollArea::vertical().max_height((ui.available_height() - 52.0).max(60.0)).show(ui, |ui| {
            for (i, (v, lines)) in all.into_iter().enumerate() {
                if i > 0 {
                    ui.add_space(8.0);
                }
                ui.label(bold(format!("Nouveautés de la {v}"), 16.0));
                for l in lines {
                    ui.label(soft(format!("•  {l}")));
                }
            }
        });
        ui.add_space(4.0);
        if primary(ui, "Compris", true) {
            let mut c = self.shared.config.lock();
            c.news = v.into();
            c.save();
        }
        true
    }
}

impl eframe::App for App<'_> {
    /// Appelé aussi quand la fenêtre est réduite.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        while let Ok(o) = self.orders.try_recv() {
            match o {
                Order::Open => {
                    ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                }
                // La mise à jour attend que la fenêtre soit fermée.
                Order::Update => {}
                Order::Quit => {
                    self.left.set(Some(o));
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                }
            }
        }
        self.news(ctx);
    }

    #[cfg_attr(not(windows), allow(unused_variables))]
    fn ui(&mut self, ui: &mut Ui, frame: &mut eframe::Frame) {
        // La barre de titre de Windows 11 se fond dans le verre.
        #[cfg(windows)]
        if let Some(w) = frame.winit_window().filter(|_| !std::mem::replace(&mut self.dressed, true)) {
            use winit::platform::windows::{Color, WindowExtWindows};
            let [r, g, b] = verre::TOP;
            w.set_title_background_color(Some(Color::from_rgb(r, g, b)));
            w.set_border_color(Some(Color::from_rgb(38, 39, 43)));
        }
        ui.painter().add(verre::backdrop(ui.ctx().content_rect()));
        egui::CentralPanel::default().frame(egui::Frame::new().inner_margin(Margin::symmetric(26, 18))).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal(|ui| {
                ui.label(bold("GlassDesk", 22.0));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let on = self.zone == Zone::Settings;
                    if link(ui, if on { "Retour" } else { "Réglages" }) {
                        (self.zone, self.new) = (if on { Zone::Wall } else { Zone::Settings }, false);
                    }
                });
            });
            self.stage(ui);
            self.aim(ui);
            self.line(ui);
            // Tout le reste de la fenêtre : ce que l'on peut changer.
            let r = ui.available_rect_before_wrap();
            ui.painter().extend(verre::panel(r, 18.0, 0.0));
            let mut inside = ui.new_child(egui::UiBuilder::new().max_rect(r.shrink2(vec2(18.0, 15.0))).layout(Layout::top_down(Align::LEFT)));
            if !self.fresh(&mut inside) {
                match self.zone {
                    Zone::Wall => self.wall(&mut inside),
                    Zone::Bar => self.bar(&mut inside),
                    Zone::Settings => self.settings(&mut inside),
                }
            }
        });
        // Un fichier est tenu au-dessus de la fenêtre.
        if ui.ctx().input(|i| !i.raw.hovered_files.is_empty()) {
            let r = ui.ctx().content_rect().shrink(14.0);
            let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Foreground, egui::Id::unique("depot")));
            p.rect_filled(r, 22, Color32::from_black_alpha(215));
            p.add(verre::rim(r, 22.0, 2.2));
            p.text(r.center(), Align2::CENTER_CENTER, "Déposez pour en faire votre fond d'écran", FontId::new(20.0, FontFamily::Name("gras".into())), TEXT);
        }
    }
}

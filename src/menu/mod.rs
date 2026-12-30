//! Le menu Démarrer en verre : un seul panneau, ramassé au-dessus de la barre. Ici, ce qu'il montre et comment il réagit.
//! Windows, de son côté, l'ouvre, lui donne les applications, et fait ce qu'on lui demande.
#[cfg(not(windows))]
pub mod apercu;
pub mod dessins;
pub mod flou;
pub mod meteo;
pub mod partout;
pub mod recherche;
pub mod reglages;
pub mod temps;

use crate::verre::{self, white};
use eframe::egui::text::{LayoutJob, TextWrapping};
use eframe::egui::{self, pos2, vec2, Align2, Color32, ColorImage, Context, CornerRadius, Event, FontFamily, FontId, Galley, Id, Key, Pos2, Rect, Response, Sense, Stroke, TextureHandle, TextureOptions, Ui, Vec2};
use meteo::{City, Weather};
use std::collections::HashMap;
use std::sync::Arc;
use temps::Now;

/// Le panneau, la place autour de lui pour son ombre, et ce qui le sépare de la barre.
pub const SIZE: Vec2 = vec2(640.0, 566.0);
pub const AROUND: f32 = 48.0;
pub const GAP: f32 = 12.0;
const ROUND: f32 = 21.0;
const TEXT: Color32 = Color32::from_rgb(243, 245, 249);
const SOFT: Color32 = Color32::from_rgb(178, 184, 196);
const INK: Color32 = Color32::from_rgb(10, 11, 14);
/// Une case d'application épinglée, et le bas du panneau.
const CELL: Vec2 = vec2(100.0, 91.0);
const FOOT: f32 = 72.0;
const ROW: f32 = 40.0;

/// Une application installée.
#[derive(Clone)]
pub struct App {
    /// Son nom pour Windows : de quoi l'ouvrir.
    pub id: String,
    pub name: String,
    /// Le nom tel qu'on le cherche, et celui du programme : voir `recherche`.
    pub plain: String,
    pub program: String,
    pub icon: Option<Arc<ColorImage>>,
}

#[derive(Clone, Default)]
pub struct Song {
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Précédent, pause, suivant.
    pub can: [bool; 3],
    pub cover: Option<Arc<ColorImage>>,
}

/// Ce que le menu montre, préparé à côté.
#[derive(Clone, Default)]
pub struct Stock {
    /// Par ordre alphabétique.
    pub apps: Vec<App>,
    pub pins: Vec<String>,
    /// Les dernières utilisées, et quand, en secondes depuis 1970.
    pub recent: Vec<(String, u64)>,
    pub song: Option<Song>,
    /// Le nom de la ville choisie, et le temps qu'il y fait.
    pub city: Option<String>,
    pub weather: Option<Weather>,
    /// Internet n'a pas répondu, la dernière fois.
    pub offline: bool,
    pub towns: Option<Towns>,
    /// Ce PC sait se mettre en veille.
    pub sleep: bool,
    /// La recherche va plus loin que les applications : tout ce qui s'ouvre sur ce PC, les réglages, et internet.
    pub wide: bool,
    /// Les disques n'ont pas encore été parcourus en entier.
    pub looking: bool,
    /// Ce que les disques ont répondu.
    pub more: More,
    /// Les épinglées et les dernières utilisées que Windows ne connaît pas : un logiciel posé dans un dossier, par exemple.
    pub extra: Vec<App>,
}
/// Ce qu'une réponse désigne, dans l'ordre où elles se suivent.
#[derive(Clone, Copy, PartialEq, Eq, Debug, PartialOrd, Ord)]
pub enum Kind {
    App,
    Program,
    Setting,
    Folder,
    File,
    Web,
}
/// Une réponse à la recherche.
#[derive(Clone)]
pub struct Thing {
    pub app: App,
    pub kind: Kind,
    /// Où il se trouve, dit simplement.
    pub place: String,
    /// Plus c'est petit, mieux il répond.
    pub score: u32,
}
#[derive(Clone, Default)]
pub struct More {
    pub asked: String,
    pub found: Vec<Thing>,
}
/// Un chemin sur un disque, et non le nom d'une application pour Windows.
pub fn is_path(id: &str) -> bool {
    id.get(1..3) == Some(":\\") || id.starts_with("\\\\") || cfg!(not(windows)) && id.starts_with('/')
}
/// Un réglage ou un outil de Windows, une page internet : rien d'autre à en faire que l'ouvrir.
fn is_other(id: &str) -> bool {
    id.starts_with("https://") || reglages::name(id).is_some()
}
/// Les villes trouvées pour un nom. `None` : internet n'a pas répondu.
#[derive(Clone, Default)]
pub struct Towns {
    pub asked: String,
    pub found: Option<Vec<(City, String)>>,
}
impl App {
    pub fn new(id: String, name: String, icon: Option<Arc<ColorImage>>) -> App {
        App { plain: recherche::plain(&name), program: recherche::program(&id), id, name, icon }
    }
}
impl Stock {
    fn app(&self, id: &str) -> Option<&App> {
        self.apps.iter().chain(&self.extra).find(|a| a.id == id)
    }
    /// Retient ce logiciel ou ce fichier trouvé sur un disque : il vient d'être épinglé, ou ouvert.
    pub fn adopt(&mut self, id: &str) {
        if self.app(id).is_none() {
            let a = self.more.found.iter().find(|t| t.app.id == id).map(|t| t.app.clone());
            self.extra.extend(a.or_else(|| reglages::name(id).map(|n| App { icon: self.gear(), ..App::new(id.into(), n.into(), None) })));
        }
    }
    /// L'image des réglages de Windows, pour chacun d'eux.
    fn gear(&self) -> Option<Arc<ColorImage>> {
        self.apps.iter().find(|a| a.id.to_lowercase().starts_with("windows.immersivecontrolpanel")).and_then(|a| a.icon.clone())
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Power {
    Sleep,
    Restart,
    Off,
}

/// Ce que la personne demande.
#[derive(Clone, Debug, PartialEq)]
pub enum Act {
    /// Ouvrir cette application. `true` : en administrateur.
    Open(String, bool),
    /// Le nouvel ordre des épinglées.
    Pins(Vec<String>),
    /// 1 : précédent, 2 : pause, 3 : suivant, 4 : ouvrir le lecteur.
    Music(usize),
    Power(Power),
    /// Lancer l'écran de veille.
    Rest,
    /// Chercher une ville par son nom, puis la choisir.
    Seek(String),
    City(City),
    /// Chercher ce qui est tapé sur les disques aussi.
    Find(String),
    /// Montrer ce fichier dans son dossier.
    Show(String),
    Close,
}

/// Une liste qui défile en douceur.
#[derive(Default)]
struct Slide {
    at: f32,
    to: f32,
}
impl Slide {
    fn roll(&mut self, ui: &Ui, area: Rect, height: f32, wheel: f32) {
        if ui.rect_contains_pointer(area) {
            self.to -= wheel;
        }
        self.to = self.to.clamp(0.0, (height - area.height()).max(0.0));
        ease(ui.ctx(), &mut self.at, self.to, 17.0);
    }
    /// Le repère, à droite, quand tout ne tient pas.
    fn mark(&self, ui: &Ui, area: Rect, height: f32) {
        if height > area.height() + 1.0 {
            let h = (area.height() * area.height() / height).max(28.0);
            let y = area.top() + (area.height() - h) * self.at / (height - area.height());
            ui.painter().rect_filled(Rect::from_min_size(pos2(area.right() + 5.0, y), vec2(3.0, h)), 1.5, white(0.30));
        }
    }
}
/// Rejoint une valeur en ralentissant.
pub fn ease(ctx: &Context, a: &mut f32, to: f32, speed: f32) {
    if (to - *a).abs() < 0.3 {
        *a = to;
    } else {
        *a += (to - *a) * (1.0 - (-ctx.input(|i| i.stable_dt).min(0.05) * speed).exp());
        ctx.request_repaint();
    }
}

struct Drag {
    id: String,
    /// Écart entre la souris et le coin de la case.
    grab: Vec2,
    to: usize,
}

/// Où est le panneau dans sa fenêtre : ce qui reste autour, et d'où il arrive en s'ouvrant.
#[derive(Clone, Copy, PartialEq)]
pub struct Stage {
    pub left: f32,
    pub top: f32,
    pub from: Vec2,
}
impl Default for Stage {
    fn default() -> Stage {
        Stage { left: AROUND, top: AROUND, from: vec2(0.0, GAP) }
    }
}

#[derive(Default)]
pub struct Menu {
    pub query: String,
    pub all: bool,
    /// On cherche sa ville, pas une application.
    town: bool,
    pub stage: Stage,
    picked: Option<usize>,
    /// La réponse choisie avec les flèches : elle le reste quand d'autres arrivent.
    chosen: Option<String>,
    /// Entrée a été pressée avant que les disques aient répondu, et quand : la meilleure réponse s'ouvrira dès qu'elle est là.
    eager: Option<f64>,
    /// Quand la dernière lettre a été tapée.
    since: f64,
    pins: Slide,
    list: Slide,
    drag: Option<Drag>,
    /// Où chaque épinglée est dessinée : elle glisse vers sa case.
    places: HashMap<String, Vec2>,
    /// Le clic droit : sur quelle application, et où.
    context: Option<(String, Pos2)>,
    asking: Option<Power>,
    /// Là où l'un ou l'autre est dessiné.
    above: Option<Rect>,
    icons: HashMap<String, TextureHandle>,
    cover: Option<(Arc<ColorImage>, TextureHandle)>,
    /// Ce qu'il y a derrière la fenêtre, déjà flou.
    pub back: Option<TextureHandle>,
    mouse: Pos2,
    glow: f32,
    /// De 0 à 1 pendant l'ouverture.
    shown: f32,
}

pub fn font(size: f32, bold: bool) -> FontId {
    FontId::new(size, if bold { FontFamily::Name("gras".into()) } else { FontFamily::Proportional })
}
/// Un texte sur une ligne, coupé s'il est trop long.
pub fn line(ui: &Ui, t: &str, size: f32, bold: bool, ink: Color32, most: f32) -> Arc<Galley> {
    let mut j = LayoutJob::simple_singleline(t.into(), font(size, bold), ink);
    j.wrap = TextWrapping { max_width: most, max_rows: 1, break_anywhere: true, ..Default::default() };
    ui.painter().layout_job(j)
}
fn put(ui: &Ui, at: Pos2, align: Align2, t: &str, size: f32, bold: bool, ink: Color32, most: f32) -> Rect {
    let g = line(ui, t, size, bold, ink, most);
    let r = align.anchor_size(at, g.size());
    ui.painter().galley(r.min, g, ink);
    r
}
/// De 0 à 1, en douceur, quand la souris est dessus.
fn lit(ui: &Ui, r: &Response, on: bool) -> f32 {
    ui.ctx().animate_bool_with_time(r.id, on, 0.11)
}
/// Le verre d'un bouton ou d'une case.
fn tile(ui: &Ui, r: Rect, round: f32, k: f32) {
    if k > 0.004 {
        ui.painter().rect_filled(r, round, white(0.105 * k));
        ui.painter().add(verre::rim(r, round, 1.15 * k));
    }
}

/// La plaque de verre : ce qu'il y a derrière, assombri, puis la lumière.
pub fn plate(p: &egui::Painter, back: Option<&TextureHandle>, window: Rect, r: Rect, round: f32, dark: f32) {
    p.add(verre::shadow(r, round, window, 0.50));
    match back {
        Some(t) => {
            let uv = Rect::from_min_max(((r.min - window.min) / window.size()).to_pos2(), ((r.max - window.min) / window.size()).to_pos2());
            let k = (255.0 * dark) as u8;
            p.add(egui::epaint::RectShape::filled(r, round, Color32::from_rgb(k, k, k.saturating_add(2))).with_texture(t.id(), uv));
            p.rect_filled(r, round, Color32::from_rgba_unmultiplied(24, 24, 28, 100));
        }
        None => drop(p.rect_filled(r, round, Color32::from_rgb(30, 31, 35))),
    }
    p.extend(verre::sheet(r, round));
}

/// La page qui cherche ces mots sur internet. Rien ne part tant qu'elle n'est pas choisie.
fn web(q: &str) -> String {
    let mut o = String::from("https://www.google.com/search?q=");
    for b in q.bytes() {
        match b {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'_' | b'.' => o.push(b as char),
            b' ' => o.push('+'),
            _ => o += &format!("%{b:02X}"),
        }
    }
    o
}

/// Un des boutons d'arrêt. Sans `power` : l'écran de veille.
struct Way {
    power: Option<Power>,
    name: &'static str,
    drawing: usize,
}
/// De droite à gauche. Certains PC ne savent pas se mettre en veille.
fn ways(sleep: bool) -> impl Iterator<Item = Way> {
    [(Some(Power::Off), "Éteindre", 2), (Some(Power::Restart), "Redémarrer", 1), (Some(Power::Sleep), "Mettre en veille", 0), (None, "Écran de veille", 3)].into_iter().map(|(power, name, drawing)| Way { power, name, drawing }).filter(move |w| sleep || w.power != Some(Power::Sleep))
}
/// Leur milieu, compté depuis la droite du bas du menu.
fn way_at(f: Rect, i: usize) -> Pos2 {
    pos2(f.right() - 35.0 - 38.0 * i as f32, f.center().y)
}
/// Le milieu d'un bouton de musique, à gauche du trait.
fn track_at(end: f32, y: f32, i: usize) -> Pos2 {
    pos2(end - 26.0 - 30.0 * (2 - i) as f32, y)
}
/// Essais : où cliquer, dans le menu. Les arrêts de droite à gauche, l'écran de veille en dernier, puis précédent, pause et suivant.
#[cfg(any(test, feature = "essai"))]
pub fn buttons(sleep: bool) -> (Vec<Pos2>, [Pos2; 3]) {
    let f = Rect::from_min_max(pos2(0.0, SIZE.y - FOOT), pos2(SIZE.x, SIZE.y));
    let all: Vec<Pos2> = (0..ways(sleep).count()).map(|i| way_at(f, i)).collect();
    let end = all[all.len() - 1].x - 30.0;
    (all, [0, 1, 2].map(|i| track_at(end, f.center().y, i)))
}

impl Menu {
    /// À chaque ouverture : tout au début, comme si de rien n'était.
    pub fn reset(&mut self) {
        let (mut icons, cover, back, stage) = (std::mem::take(&mut self.icons), self.cover.take(), self.back.take(), self.stage);
        // Celles des fichiers trouvés s'accumuleraient sur la carte graphique.
        if icons.len() > 400 {
            icons.retain(|id, _| !is_path(id));
        }
        *self = Menu { icons, cover, back, stage, ..Default::default() };
    }

    /// Essais : où il en est.
    #[cfg(feature = "essai")]
    pub fn describe(&self) -> String {
        format!("recherche={} toutes={} ville={} question={:?} choix={} liste={:.0} déplace={}", self.query, self.all, self.town, self.asking, self.context.is_some(), self.list.at.max(self.pins.at), self.drag.is_some())
    }

    fn plate(&self, ui: &Ui, window: Rect, r: Rect, round: f32, dark: f32) {
        plate(ui.painter(), self.back.as_ref(), window, r, round, dark);
    }

    fn icon(&mut self, ctx: &Context, a: &App) -> Option<TextureHandle> {
        if let Some(t) = self.icons.get(&a.id) {
            return Some(t.clone());
        }
        let i = a.icon.clone()?;
        let t = ctx.load_texture(&a.id, i, TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR });
        self.icons.insert(a.id.clone(), t.clone());
        Some(t)
    }
    fn draw_icon(&mut self, ui: &Ui, a: &App, center: Pos2, size: f32) {
        let r = Rect::from_center_size(center, Vec2::splat(size));
        match self.icon(ui.ctx(), a) {
            Some(t) => drop(ui.painter().image(t.id(), r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE)),
            None => {
                ui.painter().rect_filled(r.shrink(size * 0.06), size * 0.24, white(0.12));
                let first = a.name.chars().next().unwrap_or(' ').to_uppercase().to_string();
                ui.painter().text(center, Align2::CENTER_CENTER, first, font(size * 0.46, true), white(0.8));
            }
        }
    }

    /// Les applications qui répondent à ce qui est tapé, les meilleures d'abord.
    fn found(&self, stock: &Stock) -> Vec<usize> {
        let typed = recherche::plain(&self.query);
        let used = |id: &str| stock.recent.iter().position(|r| r.0 == id).unwrap_or(99);
        let mut v: Vec<(u32, usize, usize, usize)> = stock.apps.iter().enumerate().filter_map(|(i, a)| recherche::rank_both(&a.plain, &a.program, &typed).map(|r| (r, used(&a.id), a.plain.len(), i))).collect();
        v.sort();
        v.into_iter().map(|t| t.3).collect()
    }

    /// Les disques ont-ils répondu à ce qui est tapé ?
    fn is_answered(&self, stock: &Stock) -> bool {
        !stock.wide || stock.more.asked == self.query.trim()
    }
    /// Tout ce qui répond : la meilleure réponse d'abord, puis les autres, rangées par sorte.
    fn answers(&self, stock: &Stock) -> Vec<Thing> {
        let typed = recherche::plain(&self.query);
        let mut v: Vec<Thing> = self
            .found(stock)
            .into_iter()
            .map(|i| {
                let a = &stock.apps[i];
                Thing { app: a.clone(), kind: Kind::App, place: String::new(), score: recherche::rank_both(&a.plain, &a.program, &typed).unwrap_or(9) * 2 }
            })
            .collect();
        if !stock.wide {
            return v;
        }
        // Une application passe avant un programme aussi bien nommé, et un programme avant un fichier.
        let gear = stock.gear();
        v.extend(reglages::find(&self.query).into_iter().take(4).map(|(r, i)| {
            let (name, open, _) = reglages::ALL[i];
            Thing { app: App { icon: gear.clone(), ..App::new(open.into(), name.into(), None) }, kind: Kind::Setting, place: String::new(), score: r * 2 + 2 }
        }));
        let now = self.is_answered(stock);
        let more = stock.more.found.iter().filter(|t| now || t.app.plain.contains(&typed)).filter(|t| {
            // Le raccourci d'une application déjà trouvée n'apporte rien. Un autre logiciel du même nom, si : une version portable, par exemple.
            let link = t.app.id.len() > 4 && t.app.id.to_lowercase().ends_with(".lnk");
            !(link && t.kind == Kind::Program && v.iter().any(|a| a.kind == Kind::App && a.app.plain == t.app.plain))
        });
        let more: Vec<Thing> = more.map(|t| Thing { score: t.score + if t.kind == Kind::Folder { 2 } else { 3 }, ..t.clone() }).collect();
        v.extend(more);
        let best = (0..v.len()).min_by_key(|i| (v[*i].score, v[*i].kind, *i)).map(|i| v.remove(i));
        // Quand il y a de tout, chacun laisse de la place aux autres.
        let mixed = v.iter().any(|t| t.kind != Kind::App);
        let mut apps = 0;
        v.retain(|t| {
            apps += usize::from(t.kind == Kind::App);
            t.kind != Kind::App || !mixed || apps <= 6
        });
        v.sort_by_key(|t| t.kind);
        v.splice(0..0, best);
        let q = self.query.trim();
        v.push(Thing { app: App { name: format!("Chercher « {q} » sur internet"), ..App::new(web(q), String::new(), None) }, kind: Kind::Web, place: String::new(), score: 99 });
        v
    }
    /// Laquelle est choisie.
    fn pick(&self, all: &[Thing]) -> usize {
        self.chosen.as_ref().and_then(|c| all.iter().position(|t| t.app.id == *c)).unwrap_or(0)
    }

    /// Dessine le menu, et dit ce qui a été demandé. `shown` : de 0 à 1 pendant l'ouverture.
    pub fn show(&mut self, ui: &mut Ui, stock: &Stock, now: &Now, shown: f32) -> Vec<Act> {
        let mut acts = vec![];
        self.shown = shown;
        let window = ui.max_rect();
        let grow = 1.0 - (1.0 - shown).powi(3);
        ui.set_opacity(shown.powf(0.8));
        let r = Rect::from_min_size(window.min + vec2(self.stage.left, self.stage.top) + self.stage.from * (1.0 - grow), SIZE);
        // La touche Tab ferait choisir un bouton à egui, qu'Entrée presserait ensuite : ici, seul le menu lit le clavier.
        ui.ctx().memory_mut(|m| {
            if let Some(f) = m.focused() {
                m.surrender_focus(f);
            }
        });
        self.keys(ui, stock, &mut acts);
        // Entrée attendait la réponse des disques : la voilà, ou elle tarde trop.
        if let Some(since) = self.eager {
            if self.is_answered(stock) || ui.input(|i| i.time) - since > 0.7 {
                self.eager = None;
                let all = self.answers(stock);
                // Jamais sur internet : la personne n'a pas encore vu que rien d'autre ne répondait.
                acts.extend(all.get(self.pick(&all)).filter(|t| t.kind != Kind::Web).map(|t| Act::Open(t.app.id.clone(), false)));
            }
            ui.ctx().request_repaint();
        }

        // Le halo suit la souris, et s'éteint quand elle s'en va.
        let at = ui.ctx().pointer_latest_pos().filter(|p| r.contains(*p));
        if let Some(p) = at {
            self.mouse = p;
        }
        let mut glow = self.glow * 100.0;
        ease(ui.ctx(), &mut glow, if at.is_some() { 100.0 } else { 0.0 }, 11.0);
        self.glow = glow / 100.0;
        self.plate(ui, window, r, ROUND, 0.74);
        // Le bas du panneau, un peu plus clair.
        let foot = r.with_min_y(r.bottom() - FOOT);
        ui.painter().rect_filled(foot, CornerRadius { nw: 0, ne: 0, sw: ROUND as u8, se: ROUND as u8 }, white(0.035));
        ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, white(0.11)));
        ui.painter().add(verre::halo(r, ROUND, self.mouse, 185.0, 0.155 * self.glow));
        ui.painter().add(verre::rim(r, ROUND, 1.0));
        ui.painter().add(verre::glint(r, ROUND, self.mouse, 170.0, 0.80 * self.glow));

        // Une question ou un clic droit passe devant : le reste ne réagit plus.
        let calm = self.context.is_none() && self.asking.is_none();
        ui.scope_builder(egui::UiBuilder::new().max_rect(r), |ui| {
            if !calm {
                ui.disable();
                ui.set_opacity(shown.powf(0.8));
            }
            self.search(ui, r, stock);
            if self.town {
                self.towns(ui, r, stock, &mut acts);
            } else if !self.query.is_empty() {
                self.results(ui, r, stock, &mut acts);
            } else {
                self.tabs(ui, r);
                if self.all {
                    self.everything(ui, r, stock, &mut acts);
                } else {
                    self.pinned(ui, r, stock, &mut acts);
                    self.recent(ui, r, stock, now, &mut acts);
                }
            }
            self.footer(ui, foot, stock, now, &mut acts);
        });
        self.popup(ui, window, r, stock, &mut acts);
        self.question(ui, window, r, &mut acts);
        // Un clic ailleurs les referme. Pas celui qui vient de les ouvrir : sur un PC qui rame, l'appui et la relâche arrivent ensemble.
        if !calm && ui.input(|i| i.pointer.any_pressed()) && !ui.ctx().pointer_latest_pos().is_some_and(|p| self.above.is_some_and(|b| b.contains(p))) {
            (self.context, self.asking) = (None, None);
        }
        acts
    }

    /// Le clavier : tout ce qui est tapé va dans la recherche, sans cliquer.
    fn keys(&mut self, ui: &Ui, stock: &Stock, acts: &mut Vec<Act>) {
        let events = ui.input(|i| i.events.clone());
        for e in events {
            match e {
                Event::Text(t) | Event::Paste(t) => {
                    self.query.extend(t.chars().filter(|c| !c.is_control()));
                    if self.query.trim().is_empty() {
                        self.query.clear();
                    }
                    (self.context, self.asking) = (None, None);
                    self.since = ui.input(|i| i.time);
                    self.typed(stock, acts);
                }
                Event::Key { key: Key::Backspace, pressed: true, modifiers, .. } => {
                    if modifiers.ctrl {
                        let cut = self.query.trim_end().rfind(' ').map_or(0, |i| i + 1);
                        self.query.truncate(cut);
                    } else {
                        self.query.pop();
                    }
                    self.since = ui.input(|i| i.time);
                    self.typed(stock, acts);
                }
                // Échap revient d'abord en arrière, puis ferme.
                Event::Key { key: Key::Escape, pressed: true, .. } if self.town => (self.town, self.picked) = (false, None),
                Event::Key { key: Key::Escape, pressed: true, .. } if self.context.is_some() || self.asking.is_some() => (self.context, self.asking) = (None, None),
                Event::Key { key: Key::Escape, pressed: true, .. } => acts.push(Act::Close),
                Event::Key { key: Key::Tab, pressed: true, .. } if self.query.is_empty() && !self.town => {
                    (self.all, self.picked, self.list) = (!self.all, None, Slide::default());
                }
                Event::Key { key: Key::Enter, pressed: true, modifiers, .. } if self.context.is_none() && self.asking.is_none() => {
                    if self.town {
                        let c = self.picked.and_then(|i| self.found_towns(stock)?.get(i).map(|c| c.0.clone()));
                        self.settle(c, acts);
                    } else if !self.query.is_empty() {
                        let all = self.answers(stock);
                        let i = self.pick(&all);
                        // Une application bien nommée n'attend personne. Sinon, les disques ont peut-être mieux.
                        let sure = self.is_answered(stock) || self.chosen.is_some() || all.get(i).is_some_and(|t| t.kind == Kind::App && t.score <= 4);
                        match all.get(i) {
                            Some(t) if sure => acts.push(Act::Open(t.app.id.clone(), modifiers.ctrl && modifiers.shift)),
                            _ => self.eager = (!all.is_empty()).then(|| ui.input(|i| i.time)),
                        }
                    } else if let Some(a) = self.picked.and_then(|i| self.at(stock, i)) {
                        acts.push(Act::Open(a, modifiers.ctrl && modifiers.shift));
                    }
                }
                Event::Key { key, pressed: true, .. } => {
                    // Une case à côté dans la grille, une ligne au-dessus ou au-dessous dans une liste.
                    let grid = self.query.is_empty() && !self.all && !self.town;
                    let step = match key {
                        Key::ArrowDown => if grid { 6 } else { 1 },
                        Key::ArrowUp => if grid { -6 } else { -1 },
                        Key::ArrowRight if grid => 1,
                        Key::ArrowLeft if grid => -1,
                        _ => continue,
                    };
                    if !self.query.is_empty() && !self.town {
                        let all = self.answers(stock);
                        let to = (self.pick(&all) as i32 + step).clamp(0, all.len().max(1) as i32 - 1) as usize;
                        (self.chosen, self.eager) = (all.get(to).map(|t| t.app.id.clone()), None);
                        continue;
                    }
                    let n = if self.town { self.found_towns(stock).map_or(0, |t| t.len()) } else if self.all { stock.apps.len() } else { self.order(stock).len() } as i32;
                    self.picked = (n > 0).then(|| self.picked.map_or(0, |i| (i as i32 + step).clamp(0, n - 1) as usize));
                }
                _ => {}
            }
        }
    }
    /// Les villes qui répondent au nom tapé, si la réponse est arrivée.
    fn found_towns<'a>(&self, stock: &'a Stock) -> Option<&'a Vec<(City, String)>> {
        stock.towns.as_ref().filter(|t| t.asked == self.query.trim())?.found.as_ref()
    }
    /// Ce qui est tapé vient de changer.
    fn typed(&mut self, stock: &Stock, acts: &mut Vec<Act>) {
        self.picked = (!self.query.is_empty()).then_some(0);
        (self.list, self.chosen, self.eager) = (Slide::default(), None, None);
        let q = self.query.trim();
        if self.town && q.chars().count() >= 2 {
            acts.push(Act::Seek(q.to_string()));
        } else if !self.town && stock.wide {
            // Vide aussi : les disques n'ont alors plus rien à chercher.
            acts.push(Act::Find(q.to_string()));
        }
    }
    /// La ville est choisie : retour au menu.
    fn settle(&mut self, c: Option<City>, acts: &mut Vec<Act>) {
        if let Some(c) = c {
            acts.push(Act::City(c));
            (self.town, self.picked) = (false, None);
            self.query.clear();
        }
    }
    /// L'application choisie au clavier.
    fn at(&self, stock: &Stock, i: usize) -> Option<String> {
        if self.all { stock.apps.get(i).map(|a| a.id.clone()) } else { self.order(stock).get(i).map(|a| a.id.clone()) }
    }
    /// Les épinglées encore installées, dans leur ordre.
    fn order(&self, stock: &Stock) -> Vec<App> {
        stock.pins.iter().filter_map(|id| stock.app(id)).cloned().collect()
    }

    fn search(&self, ui: &Ui, r: Rect, stock: &Stock) {
        let f = Rect::from_min_size(r.min + vec2(20.0, 20.0), vec2(r.width() - 40.0, 46.0));
        let p = ui.painter();
        p.rect_filled(f, 15.0, white(0.075));
        p.add(verre::rim(f, 15.0, 1.25));
        dessins::magnifier(p, pos2(f.left() + 24.0, f.center().y), TEXT);
        let x = f.left() + 46.0;
        // Un texte plus long que le champ montre sa fin.
        let g = p.layout_no_wrap(self.query.clone(), font(15.5, false), TEXT);
        // Les disques cherchent encore : d'autres réponses vont peut-être arriver.
        let busy = stock.looking && !self.town && !self.query.is_empty();
        let note = if busy { put(ui, pos2(f.right() - 16.0, f.center().y), Align2::RIGHT_CENTER, "Lecture des disques…", 12.0, false, SOFT, 160.0).width() + 14.0 } else { 0.0 };
        let room = f.width() - 62.0 - note;
        let left = x - (g.size().x - room).max(0.0);
        let end = if self.query.is_empty() {
            put(ui, pos2(x + 7.0, f.center().y), Align2::LEFT_CENTER, if self.town { "Tapez le nom de votre ville…" } else if stock.wide { "Cherchez un logiciel, un fichier, un réglage…" } else { "Tapez le nom d'une application…" }, 15.5, false, SOFT, room);
            x
        } else {
            let w = g.size().x;
            p.with_clip_rect(Rect::from_x_y_ranges(x - 1.0..=x + room, f.y_range())).galley(pos2(left, f.center().y - g.size().y / 2.0), g, TEXT);
            left + w + 1.5
        };
        let t = ui.input(|i| i.time);
        if t.rem_euclid(1.06) < 0.60 {
            p.rect_filled(Rect::from_center_size(pos2(end, f.center().y), vec2(1.6, 19.0)), 0.8, TEXT);
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(265));
    }

    fn tabs(&mut self, ui: &mut Ui, r: Rect) {
        let names = ["Épinglées", "Toutes"];
        let wide = names.map(|n| line(ui, n, 13.5, false, TEXT, 200.0).size().x + 28.0);
        let all = Rect::from_min_size(r.min + vec2(20.0, 82.0), vec2(wide[0] + wide[1] + 6.0, 34.0));
        ui.painter().rect_filled(all, 12.0, white(0.055));
        ui.painter().add(verre::rim(all, 12.0, 0.75));
        let k = ui.ctx().animate_bool_with_time(Id::unique("onglet"), self.all, 0.16);
        let on = Rect::from_min_size(all.min + vec2(3.0 + wide[0] * k, 3.0), vec2(egui::lerp(wide[0]..=wide[1], k), 28.0));
        tile(ui, on, 9.5, 1.25);
        let mut x = all.left() + 3.0;
        for (i, n) in names.into_iter().enumerate() {
            let b = Rect::from_min_size(pos2(x, all.top() + 3.0), vec2(wide[i], 28.0));
            let resp = ui.interact(b, Id::unique(("onglet", i)), Sense::click());
            let mine = if i == 1 { k } else { 1.0 - k };
            put(ui, b.center(), Align2::CENTER_CENTER, n, 13.5, false, SOFT.lerp_to_gamma(TEXT, mine.max(lit(ui, &resp, resp.hovered()))), 200.0);
            if resp.clicked() {
                (self.all, self.picked, self.list) = (i == 1, None, Slide::default());
            }
            x += wide[i];
        }
    }

    /// Les molettes tournées depuis la dernière image, en points.
    fn wheel(ui: &Ui) -> f32 {
        ui.input(|i| i.events.iter().map(|e| if let Event::MouseWheel { unit, delta, .. } = e { if *unit == egui::MouseWheelUnit::Point { delta.y } else { delta.y * 105.0 } } else { 0.0 }).sum())
    }

    fn pinned(&mut self, ui: &mut Ui, r: Rect, stock: &Stock, acts: &mut Vec<Act>) {
        let area = Rect::from_min_size(r.min + vec2(20.0, 124.0), vec2(6.0 * CELL.x, 3.0 * CELL.y));
        let mut order = self.order(stock);
        // Celle qu'on déplaçait n'est plus là.
        if self.drag.as_ref().is_some_and(|d| !order.iter().any(|a| a.id == d.id)) {
            self.drag = None;
        }
        if order.is_empty() {
            put(ui, area.center() - vec2(0.0, 10.0), Align2::CENTER_CENTER, "Rien d'épinglé pour l'instant", 15.0, true, TEXT, 500.0);
            put(ui, area.center() + vec2(0.0, 14.0), Align2::CENTER_CENTER, "Dans « Toutes », un clic droit sur une application l'ajoute ici.", 13.0, false, SOFT, 560.0);
            return;
        }
        let pointer = ui.ctx().pointer_latest_pos();
        // L'épinglée qu'on déplace laisse sa place, et les autres s'écartent.
        if let (Some(d), Some(p)) = (&mut self.drag, pointer) {
            if let Some(from) = order.iter().position(|a| a.id == d.id) {
                let a = order.remove(from);
                let c = p - d.grab + CELL / 2.0 - area.min + vec2(0.0, self.pins.at);
                let (x, y) = ((c.x / CELL.x).floor().clamp(0.0, 5.0) as usize, (c.y / CELL.y).floor().max(0.0) as usize);
                d.to = (y * 6 + x).min(order.len());
                order.insert(d.to, a);
            }
        }
        // Tenue près d'un bord, elle fait défiler les rangées cachées.
        if let (Some(p), true) = (pointer, self.drag.is_some()) {
            let past = (p.y - area.bottom() + 26.0).clamp(0.0, 40.0) - (area.top() + 26.0 - p.y).clamp(0.0, 40.0);
            self.pins.to += past * 14.0 * ui.input(|i| i.stable_dt).min(0.05);
        }
        let height = order.len().div_ceil(6) as f32 * CELL.y;
        self.pins.roll(ui, area, height, Self::wheel(ui));
        self.pins.mark(ui, area, height);
        if let (Some(i), true) = (self.picked, ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { pressed: true, .. })))) {
            let y = (i / 6) as f32 * CELL.y;
            self.pins.to = self.pins.to.clamp((y + CELL.y - area.height()).max(0.0), y);
        }
        let clip = ui.painter().clip_rect();
        let mut held = None;
        for (i, a) in order.iter().enumerate() {
            let goal = vec2((i % 6) as f32 * CELL.x, (i / 6) as f32 * CELL.y);
            let at = self.places.entry(a.id.clone()).or_insert(goal);
            let mine = self.drag.as_ref().is_some_and(|d| d.id == a.id);
            if !mine {
                ease(ui.ctx(), &mut at.x, goal.x, 19.0);
                ease(ui.ctx(), &mut at.y, goal.y, 19.0);
            }
            let c = Rect::from_min_size(area.min + *at - vec2(0.0, self.pins.at), CELL);
            if mine {
                held = Some(a.clone());
                continue;
            }
            // Une rangée qui sort de la zone s'efface.
            let fade = ((c.center().y - area.top()).min(area.bottom() - c.center().y) / (CELL.y * 0.42)).clamp(0.0, 1.0);
            if fade == 0.0 {
                continue;
            }
            let resp = ui.interact(c.intersect(area), Id::unique(("épinglée", &a.id)), Sense::click_and_drag());
            let k = lit(ui, &resp, (resp.hovered() && self.drag.is_none()) || self.picked == Some(i));
            ui.scope(|ui| {
                ui.multiply_opacity(fade);
                ui.set_clip_rect(clip);
                self.cell(ui, a, c, k);
            });
            if resp.drag_started() {
                if let Some(p) = pointer {
                    self.drag = Some(Drag { id: a.id.clone(), grab: p - c.min, to: i });
                }
            } else if resp.clicked() {
                acts.push(Act::Open(a.id.clone(), false));
            } else if resp.secondary_clicked() {
                self.context = pointer.map(|p| (a.id.clone(), p));
            }
        }
        if let (Some(a), Some(p)) = (held, pointer) {
            let grab = self.drag.as_ref().map(|d| d.grab).unwrap_or_default();
            let c = Rect::from_min_size(p - grab, CELL);
            self.places.insert(a.id.clone(), c.min - area.min + vec2(0.0, self.pins.at));
            self.cell(ui, &a, c, 1.0);
            ui.ctx().request_repaint();
            if !ui.input(|i| i.pointer.any_down()) {
                self.drag = None;
                // Celles qui ne sont plus installées gardent leur tour, à la fin.
                let mut ids: Vec<String> = order.into_iter().map(|a| a.id).collect();
                ids.extend(stock.pins.iter().filter(|id| stock.app(id).is_none()).cloned());
                acts.push(Act::Pins(ids));
            }
        }
    }
    fn cell(&mut self, ui: &Ui, a: &App, c: Rect, k: f32) {
        tile(ui, c.shrink2(vec2(2.0, 1.0)), 15.0, k);
        self.draw_icon(ui, a, pos2(c.center().x, c.top() + 35.0), 40.0 * (1.0 + 0.17 * k));
        let g = line(ui, &a.name, 12.6, false, TEXT, CELL.x - 8.0);
        // Un nom trop long se lit en entier sous la souris.
        if g.elided && k > 0.0 && self.drag.is_none() {
            self.hint(ui, pos2(c.center().x, c.top() + 6.0), &a.name, k);
        }
        let r = Align2::CENTER_CENTER.anchor_size(pos2(c.center().x, c.top() + 72.0), g.size());
        ui.painter().galley(r.min, g, TEXT);
    }

    fn recent(&mut self, ui: &mut Ui, r: Rect, stock: &Stock, now: &Now, acts: &mut Vec<Act>) {
        let top = r.top() + 124.0 + 3.0 * CELL.y;
        put(ui, pos2(r.left() + 24.0, top + 15.0), Align2::LEFT_CENTER, "Dernières utilisées", 13.5, true, TEXT, 300.0);
        let used: Vec<(App, u64)> = stock.recent.iter().filter_map(|(id, t)| stock.app(id).map(|a| (a.clone(), *t))).take(4).collect();
        if used.is_empty() {
            put(ui, pos2(r.left() + 24.0, top + 48.0), Align2::LEFT_CENTER, "Les applications que vous ouvrez apparaîtront ici.", 13.0, false, SOFT, 560.0);
        }
        let w = (r.width() - 40.0 - 24.0) / 4.0;
        for (i, (a, t)) in used.iter().enumerate() {
            let c = Rect::from_min_size(pos2(r.left() + 20.0 + i as f32 * (w + 8.0), top + 31.0), vec2(w, 45.0));
            let resp = ui.interact(c, Id::unique(("dernière", i)), Sense::click());
            let k = lit(ui, &resp, resp.hovered());
            tile(ui, c, 13.0, 0.52 + 0.75 * k);
            self.draw_icon(ui, a, pos2(c.left() + 23.0, c.center().y), 24.0 * (1.0 + 0.12 * k));
            put(ui, pos2(c.left() + 43.0, c.center().y - 8.0), Align2::LEFT_CENTER, &a.name, 13.0, false, TEXT, w - 50.0);
            put(ui, pos2(c.left() + 43.0, c.center().y + 8.5), Align2::LEFT_CENTER, &now.since(*t), 11.5, false, SOFT, w - 50.0);
            self.after(ui, a, &resp, acts);
        }
    }

    /// Une ligne de liste. Renvoie ce que la souris y fait.
    fn row(&mut self, ui: &mut Ui, a: &App, c: Rect, area: Rect, picked: bool, icon: f32, size: f32) -> Response {
        let fade = ((c.center().y - area.top()).min(area.bottom() - c.center().y) / (c.height() * 0.6)).clamp(0.0, 1.0);
        let resp = ui.interact(c.intersect(area), Id::unique(("ligne", &a.id)), Sense::click());
        let k = lit(ui, &resp, resp.hovered() || picked);
        ui.scope(|ui| {
            ui.multiply_opacity(fade);
            tile(ui, c.shrink2(vec2(0.0, 1.0)), 12.0, k);
            self.draw_icon(ui, a, pos2(c.left() + 14.0 + icon / 2.0, c.center().y), icon * (1.0 + 0.08 * k));
            put(ui, pos2(c.left() + 28.0 + icon, c.center().y), Align2::LEFT_CENTER, &a.name, size, false, TEXT, c.width() - icon - 40.0);
        });
        resp
    }

    /// Toutes les applications, par ordre alphabétique, sous leur première lettre.
    fn everything(&mut self, ui: &mut Ui, r: Rect, stock: &Stock, acts: &mut Vec<Act>) {
        let area = Rect::from_min_max(r.min + vec2(20.0, 126.0), pos2(r.right() - 22.0, r.bottom() - FOOT - 6.0));
        // Deux colonnes sous chaque lettre.
        let wide = (area.width() - 8.0) / 2.0;
        let mut y = 0.0;
        let mut spots: Vec<(usize, Rect)> = vec![];
        let mut heads: Vec<(char, f32)> = vec![];
        let letter = |a: &App| a.plain.chars().next().filter(|c| c.is_alphabetic()).map_or('#', |c| c.to_ascii_uppercase());
        let mut from = 0;
        while from < stock.apps.len() {
            let l = letter(&stock.apps[from]);
            let to = (from..stock.apps.len()).find(|i| letter(&stock.apps[*i]) != l).unwrap_or(stock.apps.len());
            heads.push((l, y));
            y += 26.0;
            let half = (to - from).div_ceil(2);
            for i in from..to {
                let (col, row) = ((i - from) / half, (i - from) % half);
                spots.push((i, Rect::from_min_size(pos2(col as f32 * (wide + 8.0), y + row as f32 * ROW), vec2(wide, ROW))));
            }
            y += half as f32 * ROW + 8.0;
            from = to;
        }
        if let (Some((_, s)), true) = (self.picked.and_then(|i| spots.get(i)), ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { pressed: true, .. })))) {
            self.list.to = self.list.to.clamp((s.bottom() + 12.0 - area.height()).max(0.0), (s.top() - 34.0).max(0.0));
        }
        self.list.roll(ui, area, y, Self::wheel(ui));
        self.list.mark(ui, area, y);
        let up = area.min.to_vec2() - vec2(0.0, self.list.at);
        for (l, y) in heads {
            let c = pos2(area.left() + 14.0, y + up.y + 13.0);
            let fade = ((c.y - area.top()).min(area.bottom() - c.y) / 14.0).clamp(0.0, 1.0);
            if fade > 0.0 {
                ui.painter().text(c, Align2::LEFT_CENTER, l, font(13.0, true), SOFT.gamma_multiply(fade));
            }
        }
        for (i, s) in spots {
            let c = s.translate(up);
            if !area.intersects(c) {
                continue;
            }
            let a = stock.apps[i].clone();
            let resp = self.row(ui, &a, c, area, self.picked == Some(i), 26.0, 13.8);
            self.after(ui, &a, &resp, acts);
        }
    }
    /// Un clic sur une ligne : ouvrir, ou le choix du clic droit.
    fn after(&mut self, ui: &Ui, a: &App, resp: &Response, acts: &mut Vec<Act>) {
        if resp.clicked() {
            acts.push(Act::Open(a.id.clone(), false));
        } else if resp.secondary_clicked() && !a.id.starts_with("https://") {
            self.context = ui.ctx().pointer_latest_pos().map(|p| (a.id.clone(), p));
        }
    }

    fn results(&mut self, ui: &mut Ui, r: Rect, stock: &Stock, acts: &mut Vec<Act>) {
        let area = Rect::from_min_max(r.min + vec2(20.0, 80.0), pos2(r.right() - 22.0, r.bottom() - FOOT - 6.0));
        let found = self.answers(stock);
        if found.is_empty() {
            put(ui, area.center() - vec2(0.0, 24.0), Align2::CENTER_CENTER, "Aucune application de ce nom", 16.0, true, TEXT, 540.0);
            put(ui, area.center() + vec2(0.0, 4.0), Align2::CENTER_CENTER, "Pour chercher aussi dans vos fichiers : Windows + S", 13.0, false, SOFT, 540.0);
            return;
        }
        // Le temps que les disques répondent, mieux vaut ne rien dire que « rien de ce nom ».
        let alone = found.len() == 1 && found[0].kind == Kind::Web;
        if alone && !self.is_answered(stock) && ui.input(|i| i.time) - self.since < 0.3 {
            return ui.ctx().request_repaint();
        }
        let picked = self.pick(&found);
        // La première, en grand : la touche Entrée l'ouvre. Les autres, sous le nom de leur sorte quand il y en a plusieurs.
        let head = 70.0;
        let rest = &found[1..];
        let titled = rest.iter().any(|t| !matches!(t.kind, Kind::App | Kind::Web));
        let mut places: Vec<(f32, f32)> = vec![(0.0, head)];
        let mut titles: Vec<(&str, f32)> = vec![];
        let mut y = head + 8.0;
        for (n, t) in rest.iter().enumerate() {
            if titled && (n == 0 || rest[n - 1].kind != t.kind) {
                let name = match t.kind {
                    Kind::App => "Applications",
                    Kind::Program => "Logiciels sur vos disques",
                    Kind::Setting => "Réglages de Windows",
                    Kind::Folder => "Dossiers",
                    Kind::File => "Fichiers",
                    Kind::Web => "",
                };
                if name.is_empty() {
                    y += 6.0;
                } else {
                    titles.push((name, y));
                    y += 27.0;
                }
            }
            places.push((y, 44.0));
            y += 44.0;
        }
        let height = y;
        // Rien d'autre qu'internet : dire où en sont les disques.
        if alone {
            let (a, b) = if stock.looking { ("Vos disques sont en cours de lecture", "Ce que vous cherchez apparaîtra ici dès qu'il sera trouvé.") } else { ("Rien de ce nom sur ce PC", "Essayez un autre mot, ou le nom du dossier où il se trouve.") };
            put(ui, area.center() + vec2(0.0, 6.0), Align2::CENTER_CENTER, a, 15.0, true, TEXT, 540.0);
            put(ui, area.center() + vec2(0.0, 32.0), Align2::CENTER_CENTER, b, 13.0, false, SOFT, 540.0);
        }
        if ui.input(|i| i.events.iter().any(|e| matches!(e, Event::Key { pressed: true, .. }))) {
            let (y, h) = places[picked];
            // Le nom de sa sorte reste visible au-dessus de la première.
            let over = if titles.iter().any(|(_, t)| *t + 27.0 == y) { 27.0 } else { 0.0 };
            self.list.to = self.list.to.clamp((y + h - area.height()).max(0.0), if picked == 0 { 0.0 } else { y - over });
        }
        self.list.roll(ui, area, height, Self::wheel(ui));
        self.list.mark(ui, area, height);
        for (t, y) in titles {
            let c = pos2(area.left() + 14.0, area.top() + y - self.list.at + 15.0);
            let fade = ((c.y - area.top()).min(area.bottom() - c.y) / 14.0).clamp(0.0, 1.0);
            if fade > 0.0 {
                ui.painter().text(c, Align2::LEFT_CENTER, t, font(12.6, true), SOFT.gamma_multiply(fade));
            }
        }
        for (n, t) in found.iter().enumerate() {
            let (y, h) = places[n];
            let c = Rect::from_min_size(area.min + vec2(0.0, y - self.list.at), vec2(area.width(), h));
            if !area.intersects(c) {
                continue;
            }
            let resp = if n > 0 { self.answer(ui, t, c, area, picked == n) } else { self.best(ui, t, c, area, picked == 0) };
            self.after(ui, &t.app, &resp, acts);
        }
    }
    /// La meilleure réponse, en grand.
    fn best(&mut self, ui: &mut Ui, t: &Thing, c: Rect, area: Rect, picked: bool) -> Response {
        let a = &t.app;
        let resp = ui.interact(c.intersect(area), Id::unique(("ligne", &a.id)), Sense::click());
        let k = lit(ui, &resp, resp.hovered() || picked);
        let fade = ((c.bottom() - area.top() - 24.0) / 24.0).clamp(0.0, 1.0);
        let kind = match t.kind {
            Kind::App => "Application",
            Kind::Program => "Logiciel",
            Kind::Setting => "Réglage de Windows",
            Kind::Folder => "Dossier",
            Kind::File => "Fichier",
            Kind::Web => "Dans votre navigateur",
        };
        ui.scope(|ui| {
            ui.multiply_opacity(fade);
            tile(ui, c, 16.0, 0.35 + 0.80 * k);
            self.face(ui, t, pos2(c.left() + 40.0, c.center().y), 46.0);
            put(ui, pos2(c.left() + 78.0, c.center().y - 10.0), Align2::LEFT_CENTER, &a.name, 17.0, true, TEXT, c.width() - 190.0);
            let under = if t.place.is_empty() { kind.to_string() } else { format!("{kind}  ·  {}", t.place) };
            put(ui, pos2(c.left() + 78.0, c.center().y + 13.0), Align2::LEFT_CENTER, &under, 12.5, false, SOFT, c.width() - 190.0);
            let g = line(ui, "Entrée", 12.0, false, TEXT, 100.0);
            let key = Align2::RIGHT_CENTER.anchor_size(pos2(c.right() - 18.0, c.center().y), g.size() + vec2(18.0, 10.0));
            ui.painter().rect_filled(key, 8.0, white(0.09 * k));
            ui.painter().add(verre::rim(key, 8.0, 1.1 * k));
            ui.painter().galley_with_override_text_color(key.min + vec2(9.0, 5.0), g, SOFT.gamma_multiply(k));
        });
        resp
    }
    /// Une autre réponse : son nom, et où il se trouve, à droite.
    fn answer(&mut self, ui: &mut Ui, t: &Thing, c: Rect, area: Rect, picked: bool) -> Response {
        let fade = ((c.center().y - area.top()).min(area.bottom() - c.center().y) / (c.height() * 0.6)).clamp(0.0, 1.0);
        let resp = ui.interact(c.intersect(area), Id::unique(("ligne", &t.app.id)), Sense::click());
        let k = lit(ui, &resp, resp.hovered() || picked);
        ui.scope(|ui| {
            ui.multiply_opacity(fade);
            tile(ui, c.shrink2(vec2(0.0, 1.0)), 12.0, k);
            self.face(ui, t, pos2(c.left() + 28.0, c.center().y), 28.0 * (1.0 + 0.08 * k));
            let left = c.left() + 56.0;
            // Le nom d'abord : l'endroit prend la place qui reste.
            let name = line(ui, &t.app.name, 14.2, false, TEXT, if t.place.is_empty() { c.width() - 68.0 } else { c.width() * 0.60 });
            let room = c.right() - 14.0 - (left + name.size().x + 18.0);
            ui.painter().galley(pos2(left, c.center().y - name.size().y / 2.0), name, TEXT);
            if !t.place.is_empty() {
                put(ui, pos2(c.right() - 14.0, c.center().y), Align2::RIGHT_CENTER, &t.place, 12.3, false, SOFT, room);
            }
        });
        resp
    }
    /// L'image d'une réponse. Internet n'en a pas : c'est une loupe.
    fn face(&mut self, ui: &Ui, t: &Thing, center: Pos2, size: f32) {
        if t.kind == Kind::Web {
            ui.painter().rect_filled(Rect::from_center_size(center, Vec2::splat(size * 0.92)), size * 0.26, white(0.10));
            dessins::magnifier(ui.painter(), center, TEXT);
        } else {
            self.draw_icon(ui, &t.app, center, size);
        }
    }

    /// Choisir la ville de la météo.
    fn towns(&mut self, ui: &mut Ui, r: Rect, stock: &Stock, acts: &mut Vec<Act>) {
        let area = Rect::from_min_max(r.min + vec2(20.0, 80.0), pos2(r.right() - 22.0, r.bottom() - FOOT - 6.0));
        put(ui, pos2(area.center().x, area.bottom() - 16.0), Align2::CENTER_CENTER, "Seule cette ville est envoyée, à Open-Meteo : un service gratuit, sans compte.", 12.3, false, SOFT, 580.0);
        let say = |a: &str, b: &str| {
            put(ui, area.center() - vec2(0.0, 24.0), Align2::CENTER_CENTER, a, 16.0, true, TEXT, 540.0);
            put(ui, area.center() + vec2(0.0, 4.0), Align2::CENTER_CENTER, b, 13.0, false, SOFT, 540.0);
        };
        if self.query.trim().chars().count() < 2 {
            return say("La météo de quelle ville ?", "Vous pourrez en changer en cliquant sur la météo.");
        }
        let Some(t) = stock.towns.as_ref().filter(|t| t.asked == self.query.trim()) else { return say("Recherche…", "") };
        let Some(found) = &t.found else { return say("Internet ne répond pas", "Réessayez dans un instant.") };
        if found.is_empty() {
            return say("Aucune ville de ce nom", "Vérifiez l'orthographe, ou essayez la grande ville la plus proche.");
        }
        for (n, (c, place)) in found.iter().enumerate() {
            let b = Rect::from_min_size(area.min + vec2(0.0, n as f32 * 56.0), vec2(area.width(), 52.0));
            let resp = ui.interact(b, Id::unique(("ville", n)), Sense::click());
            let k = lit(ui, &resp, resp.hovered() || self.picked == Some(n));
            tile(ui, b, 14.0, 0.30 + 0.85 * k);
            put(ui, pos2(b.left() + 20.0, b.center().y - 9.0), Align2::LEFT_CENTER, &c.name, 14.8, true, TEXT, 540.0);
            put(ui, pos2(b.left() + 20.0, b.center().y + 11.0), Align2::LEFT_CENTER, place, 12.3, false, SOFT, 540.0);
            if resp.clicked() {
                self.settle(Some(c.clone()), acts);
            }
        }
    }

    fn footer(&mut self, ui: &mut Ui, f: Rect, stock: &Stock, now: &Now, acts: &mut Vec<Act>) {
        let y = f.center().y;
        let a = put(ui, pos2(f.left() + 21.0, y - 10.0), Align2::LEFT_CENTER, &now.clock(), 22.0, true, TEXT, 200.0);
        let b = put(ui, pos2(f.left() + 21.0, y + 14.0), Align2::LEFT_CENTER, &now.date(), 12.3, false, SOFT, 200.0);
        let mut x = a.right().max(b.right()) + 20.0;

        // La météo de la ville choisie. Sans ville, de quoi la choisir.
        let w = match (&stock.city, stock.weather) {
            (_, Some(w)) => Some((w.sky, w.day, format!("{}°", w.degrees))),
            (None, None) => Some((meteo::Sky::Few, true, "Ma ville".to_string())),
            (Some(_), None) if stock.offline => Some((meteo::Sky::Cloud, true, "–".to_string())),
            _ => None,
        };
        if let Some((sky, day, t)) = w {
            let g = line(ui, &t, if stock.city.is_some() { 16.0 } else { 12.5 }, stock.city.is_some(), TEXT, 90.0);
            let c = Rect::from_min_size(pos2(x - 8.0, y - 20.0), vec2(46.0 + g.size().x + 8.0, 40.0));
            let resp = ui.interact(c, Id::unique("météo"), Sense::click());
            let k = lit(ui, &resp, resp.hovered());
            tile(ui, c, 12.0, k * 0.8);
            dessins::sky(ui.painter(), Rect::from_min_size(pos2(x, y - 13.0), vec2(33.0, 33.0)), sky, day);
            ui.painter().galley(pos2(x + 40.0, y - g.size().y / 2.0), g, TEXT);
            if let (Some(city), false) = (&stock.city, self.town) {
                let t = stock.weather.map_or("Internet ne répond pas".into(), |w| format!("{city} : {}, de {}° à {}°", w.words, w.low, w.high));
                self.hint(ui, pos2(c.center().x, f.top() - 9.0), &t, k);
            }
            if resp.clicked() {
                (self.town, self.picked, self.list) = (!self.town, None, Slide::default());
                self.query.clear();
            }
            x = c.right() + 8.0;
        }

        // L'arrêt, tout à droite, puis ce qui arrête un peu moins, jusqu'à l'écran de veille.
        for (i, way) in ways(stock.sleep).enumerate() {
            let c = Rect::from_center_size(way_at(f, i), vec2(33.0, 33.0));
            let resp = ui.interact(c, Id::unique(("arrêt", way.name)), Sense::click());
            let k = lit(ui, &resp, resp.hovered() || way.power.is_some() && self.asking == way.power);
            tile(ui, c, 12.0, 0.55 + 0.85 * k);
            dessins::power(ui.painter(), c.center(), way.drawing, TEXT);
            self.hint(ui, pos2(c.center().x, f.top() - 9.0), way.name, if self.asking.is_none() { k } else { 0.0 });
            if resp.clicked() {
                match way.power {
                    None => acts.push(Act::Rest),
                    Some(Power::Sleep) => acts.push(Act::Power(Power::Sleep)),
                    p => self.asking = p,
                }
            }
        }
        let end = way_at(f, ways(stock.sleep).count() - 1).x - 30.0;

        let Some(s) = &stock.song else { return };
        ui.painter().vline(end, y - 15.0..=y + 15.0, Stroke::new(1.0, white(0.14)));
        for i in 0..3 {
            let c = Rect::from_center_size(track_at(end, y, i), vec2(29.0, 29.0));
            let resp = ui.interact(c, Id::unique(("musique", i)), if s.can[i] { Sense::click() } else { Sense::hover() });
            tile(ui, c, 10.0, lit(ui, &resp, resp.hovered() && s.can[i]));
            dessins::track(ui.painter(), c.center(), i, s.playing, if s.can[i] { TEXT } else { white(0.35) });
            if resp.clicked() {
                acts.push(Act::Music(i + 1));
            }
        }
        let right = track_at(end, y, 0).x - 19.0;
        // La pochette et le titre, dans la place qui reste.
        let left = (right - 126.0).max(x);
        let c = Rect::from_min_max(pos2(left, y - 20.0), pos2(right, y + 20.0));
        if c.width() < 44.0 {
            return;
        }
        let resp = ui.interact(c, Id::unique("pochette"), Sense::click());
        let k = lit(ui, &resp, resp.hovered());
        let art = Rect::from_min_size(pos2(c.left(), y - 19.0), vec2(38.0, 38.0));
        if self.cover.as_ref().map(|c| Arc::as_ptr(&c.0)) != s.cover.as_ref().map(Arc::as_ptr) {
            self.cover = s.cover.clone().map(|i| (i.clone(), ui.ctx().load_texture("pochette", i, TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR })));
        }
        match &self.cover {
            Some((_, t)) => drop(ui.painter().add(egui::epaint::RectShape::filled(art, 10.0, Color32::WHITE).with_texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))))),
            None => {
                ui.painter().rect_filled(art, 10.0, white(0.11));
                dessins::track(ui.painter(), art.center(), 1, false, SOFT);
            }
        }
        ui.painter().add(verre::rim(art, 10.0, 1.1 + k));
        put(ui, pos2(art.right() + 10.0, y - 8.5), Align2::LEFT_CENTER, &s.title, 12.8, true, TEXT, right - art.right() - 12.0);
        put(ui, pos2(art.right() + 10.0, y + 8.5), Align2::LEFT_CENTER, &s.artist, 11.6, false, SOFT, right - art.right() - 12.0);
        if resp.clicked() {
            acts.push(Act::Music(4));
        }
    }

    /// Quelques mots au-dessus d'un bouton survolé.
    fn hint(&self, ui: &Ui, at: Pos2, t: &str, k: f32) {
        // Elle n'apparaît pas avant le menu lui-même.
        let k = k * self.shown.powi(2);
        if k <= 0.01 {
            return;
        }
        let g = line(ui, t, 12.3, false, TEXT.gamma_multiply(k), 400.0);
        let r = Align2::CENTER_BOTTOM.anchor_size(at - vec2(0.0, 2.0 * k), g.size() + vec2(20.0, 11.0));
        let p = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("bulle")));
        p.rect_filled(r, 9.0, Color32::from_rgba_unmultiplied(20, 21, 25, (238.0 * k) as u8));
        p.add(verre::rim(r, 9.0, k));
        p.galley(r.min + vec2(10.0, 5.5), g, TEXT);
    }

    /// Le clic droit : épingler, retirer, ouvrir en administrateur.
    fn popup(&mut self, ui: &mut Ui, window: Rect, r: Rect, stock: &Stock, acts: &mut Vec<Act>) {
        let Some((id, at)) = self.context.clone() else { return };
        let pinned = stock.pins.contains(&id);
        let mut what = vec![(if pinned { "Retirer des épinglées" } else { "Épingler" }, 0)];
        // Windows ne permet pas l'administrateur aux applications du Store, sauf à son terminal, ni à un simple fichier.
        let able = if is_path(&id) { ["exe", "lnk", "bat", "cmd"].iter().any(|e| id.to_lowercase().ends_with(&format!(".{e}"))) } else { !is_other(&id) && (!id.contains('!') || id.starts_with("Microsoft.WindowsTerminal")) };
        if able {
            what.push(("Ouvrir en administrateur", 1));
        }
        if is_path(&id) {
            what.push(("Montrer dans son dossier", 2));
        }
        let size = vec2(218.0, 12.0 + 36.0 * what.len() as f32);
        let b = Rect::from_min_size(pos2(at.x.min(r.right() - size.x - 10.0), at.y.min(r.bottom() - size.y - 10.0)), size);
        self.over(ui, window, b, 15.0);
        for (i, (t, does)) in what.into_iter().enumerate() {
            let c = Rect::from_min_size(b.min + vec2(6.0, 6.0 + 36.0 * i as f32), vec2(size.x - 12.0, 36.0));
            let resp = ui.interact(c, Id::unique(("choix", i)), Sense::click());
            tile(ui, c.shrink(1.0), 10.0, lit(ui, &resp, resp.hovered()));
            put(ui, pos2(c.left() + 14.0, c.center().y), Align2::LEFT_CENTER, t, 13.5, false, TEXT, 200.0);
            if resp.clicked() {
                self.context = None;
                acts.push(match does {
                    1 => Act::Open(id.clone(), true),
                    2 => Act::Show(id.clone()),
                    _ if pinned => {
                        self.places.remove(&id);
                        Act::Pins(stock.pins.iter().filter(|p| **p != id).cloned().collect())
                    }
                    _ => Act::Pins(stock.pins.iter().cloned().chain([id.clone()]).collect()),
                });
            }
        }
    }

    /// Avant d'éteindre ou de redémarrer.
    fn question(&mut self, ui: &mut Ui, window: Rect, r: Rect, acts: &mut Vec<Act>) {
        let Some(p) = self.asking else { return };
        let b = Rect::from_min_max(pos2(r.right() - 20.0 - 286.0, r.bottom() - FOOT - 12.0 - 132.0), pos2(r.right() - 20.0, r.bottom() - FOOT - 12.0));
        self.over(ui, window, b, 18.0);
        let (title, go) = if p == Power::Off { ("Éteindre le PC ?", "Éteindre") } else { ("Redémarrer le PC ?", "Redémarrer") };
        put(ui, b.min + vec2(20.0, 27.0), Align2::LEFT_CENTER, title, 16.0, true, TEXT, 240.0);
        put(ui, b.min + vec2(20.0, 50.0), Align2::LEFT_CENTER, "Enregistrez d'abord ce qui est ouvert.", 12.8, false, SOFT, 250.0);
        for (i, t) in ["Annuler", go].into_iter().enumerate() {
            let c = Rect::from_min_size(pos2(b.left() + 18.0 + 128.0 * i as f32, b.bottom() - 52.0), vec2(122.0, 36.0));
            let resp = ui.interact(c, Id::unique(("réponse", i)), Sense::click());
            let k = lit(ui, &resp, resp.hovered());
            ui.painter().extend(if i == 1 { verre::bright(c, k, 1.0) } else { verre::dark(c, k, 1.0) });
            put(ui, c.center(), Align2::CENTER_CENTER, t, 13.8, true, if i == 1 { INK } else { TEXT }, 110.0);
            if resp.clicked() {
                self.asking = None;
                if i == 1 {
                    acts.push(Act::Power(p));
                }
            }
        }
    }
    /// Une plaque par-dessus les autres.
    fn over(&mut self, ui: &Ui, window: Rect, b: Rect, round: f32) {
        self.above = Some(b);
        self.plate(ui, window, b, round, 0.40);
        ui.painter().rect_filled(b, round, Color32::from_rgba_unmultiplied(20, 21, 25, 150));
        ui.painter().add(verre::rim(b, round, 1.35));
    }
}

/// Le menu sans fenêtre : des gestes, et ce qu'il demande.
#[cfg(test)]
mod tests {
    use super::*;
    use eframe::egui::{Modifiers, PointerButton, RawInput};

    struct Play {
        ctx: Context,
        menu: Menu,
        stock: Stock,
        time: f64,
    }
    impl Play {
        fn new() -> Play {
            let ctx = Context::default();
            crate::ui::style(&ctx);
            let names = ["Bloc-notes", "Brave", "Calculatrice", "Discord", "Explorateur de fichiers", "OBS Studio", "Paramètres", "Steam"];
            let apps: Vec<App> = names.iter().map(|n| App::new(n.to_string(), n.to_string(), None)).collect();
            let stock = Stock { apps, pins: ["Discord", "Brave", "Steam", "Parti", "Paramètres"].map(String::from).to_vec(), sleep: true, ..Default::default() };
            let mut p = Play { ctx, menu: Menu::default(), stock, time: 0.0 };
            p.wait(3);
            p
        }
        /// Une image, avec ces événements. Renvoie ce que le menu demande, sauf ce qu'il fait déjà lui-même.
        fn frame(&mut self, events: Vec<Event>) -> Vec<Act> {
            self.time += 1.0 / 60.0;
            let size = SIZE + vec2(2.0 * AROUND, AROUND + GAP);
            let raw = RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), time: Some(self.time), events, focused: true, ..Default::default() };
            let mut acts = vec![];
            let (menu, stock) = (&mut self.menu, &self.stock);
            let mut out = self.ctx.run_ui(raw, |ui| acts = menu.show(ui, stock, &Now { weekday: 5, month: 12, day: 25, ..Default::default() }, 1.0));
            out.textures_delta.clear();
            if let Some(Act::Pins(p)) = acts.last() {
                self.stock.pins = p.clone();
            }
            acts
        }
        fn wait(&mut self, frames: usize) -> Vec<Act> {
            (0..frames).flat_map(|_| self.frame(vec![])).collect()
        }
        fn write(&mut self, t: &str) -> Vec<Act> {
            t.chars().flat_map(|c| self.frame(vec![Event::Text(c.to_string())])).collect()
        }
        fn key(&mut self, key: Key) -> Vec<Act> {
            self.frame(vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }])
        }
        fn button(&mut self, (x, y): (f32, f32), b: PointerButton, pressed: bool) -> Vec<Act> {
            let pos = pos2(AROUND + x, AROUND + y);
            self.frame(vec![Event::PointerMoved(pos), Event::PointerButton { pos, button: b, pressed, modifiers: Modifiers::NONE }])
        }
        fn press(&mut self, at: (f32, f32), b: PointerButton) -> Vec<Act> {
            self.frame(vec![Event::PointerMoved(pos2(AROUND + at.0, AROUND + at.1))]);
            let mut v = self.button(at, b, true);
            v.extend(self.button(at, b, false));
            v.extend(self.wait(2));
            v
        }
        fn click(&mut self, at: (f32, f32)) -> Vec<Act> {
            self.press(at, PointerButton::Primary)
        }
        /// Sur un PC qui rame, tout arrive dans la même image.
        fn burst(&mut self, at: (f32, f32), b: PointerButton) -> Vec<Act> {
            let pos = pos2(AROUND + at.0, AROUND + at.1);
            let button = |pressed| Event::PointerButton { pos, button: b, pressed, modifiers: Modifiers::NONE };
            let mut v = self.frame(vec![Event::PointerMoved(pos), button(true), button(false)]);
            v.extend(self.wait(2));
            v
        }
        fn pins(&self) -> Vec<&str> {
            self.stock.pins.iter().map(String::as_str).collect()
        }
    }
    /// Le milieu de l'icône d'une épinglée.
    fn pin(i: usize) -> (f32, f32) {
        (70.0 + 100.0 * (i % 6) as f32, 160.0 + 91.0 * (i / 6) as f32)
    }
    fn open(n: &str) -> Vec<Act> {
        vec![Act::Open(n.into(), false)]
    }

    #[test]
    fn opens_what_is_typed() {
        let mut p = Play::new();
        assert!(p.write("disc").is_empty());
        assert_eq!(p.key(Key::Enter), open("Discord"));
        // Les flèches descendent dans les réponses, et effacer revient aux épinglées.
        p.menu.reset();
        p.write("st");
        p.key(Key::ArrowDown);
        assert_eq!(p.key(Key::Enter), open("OBS Studio"));
        (0..4).for_each(|_| drop(p.key(Key::Backspace)));
        assert!(p.menu.query.is_empty());
        assert_eq!(p.click(pin(1)), open("Brave"));
        // Rien ne répond à ce nom : Entrée ne fait rien, Échap ferme.
        p.write("zzz");
        assert!(p.key(Key::Enter).is_empty());
        assert_eq!(p.key(Key::Escape), [Act::Close]);
    }

    #[test]
    fn walks_through_the_grid_and_the_list() {
        let mut p = Play::new();
        p.key(Key::ArrowRight);
        p.key(Key::ArrowRight);
        assert_eq!(p.key(Key::Enter), open("Brave"));
        p.key(Key::Tab);
        assert!(p.menu.all);
        (0..3).for_each(|_| drop(p.key(Key::ArrowDown)));
        assert_eq!(p.key(Key::Enter), open("Calculatrice"));
    }

    #[test]
    fn moves_a_pin() {
        let mut p = Play::new();
        p.button(pin(0), PointerButton::Primary, true);
        for i in 1..=20 {
            let x = pin(0).0 + 10.0 * i as f32;
            assert!(p.frame(vec![Event::PointerMoved(pos2(AROUND + x, AROUND + pin(0).1))]).is_empty());
        }
        let v = p.button(pin(2), PointerButton::Primary, false);
        // Déplacer n'ouvre rien, et une application désinstallée garde sa place à la fin.
        assert!(v.iter().all(|a| matches!(a, Act::Pins(_))) && !v.is_empty(), "{v:?}");
        assert_eq!(p.pins(), ["Brave", "Steam", "Discord", "Paramètres", "Parti"]);
        assert!(p.wait(5).is_empty());
        assert_eq!(p.click(pin(0)), open("Brave"));
    }

    #[test]
    fn pins_and_unpins() {
        let mut p = Play::new();
        p.press(pin(1), PointerButton::Secondary);
        // Le premier choix est juste sous la souris.
        assert!(matches!(&p.click((pin(1).0 + 40.0, pin(1).1 + 24.0))[..], [Act::Pins(_)]));
        assert_eq!(p.pins(), ["Discord", "Steam", "Parti", "Paramètres"]);
        p.write("brave");
        p.press((200.0, 115.0), PointerButton::Secondary);
        p.click((240.0, 139.0));
        assert_eq!(p.pins().last(), Some(&"Brave"));
        // Un clic à côté referme le choix, sans rien ouvrir.
        p.press((200.0, 115.0), PointerButton::Secondary);
        assert!(p.menu.context.is_some());
        assert!(p.click((560.0, 400.0)).is_empty() && p.menu.context.is_none());
        // En administrateur.
        p.press((200.0, 115.0), PointerButton::Secondary);
        assert_eq!(p.click((240.0, 175.0)), [Act::Open("Brave".into(), true)]);
    }

    /// La liste change pendant que le menu est ouvert, ou n'est pas encore là : il tient bon.
    #[test]
    fn survives_a_changing_list() {
        for all in [false, true] {
            let mut p = Play::new();
            if all {
                p.key(Key::Tab);
            }
            (0..5).for_each(|_| drop(p.key(Key::ArrowDown)));
            let apps = std::mem::take(&mut p.stock.apps);
            p.wait(2);
            for k in [Key::ArrowDown, Key::ArrowUp, Key::Enter, Key::Tab, Key::Enter] {
                assert!(p.key(k).is_empty());
            }
            p.write("a");
            assert!(p.key(Key::Enter).is_empty());
            p.stock.apps = apps[..2].to_vec();
            p.wait(2);
            assert_eq!(p.key(Key::Enter), open("Brave"));
        }
        // Une épinglée retirée d'ailleurs pendant qu'on la déplace.
        let mut p = Play::new();
        p.button(pin(0), PointerButton::Primary, true);
        p.frame(vec![Event::PointerMoved(pos2(AROUND + 200.0, AROUND + 200.0))]);
        p.wait(2);
        p.stock.pins.clear();
        p.wait(2);
        assert!(p.button(pin(3), PointerButton::Primary, false).is_empty());
        assert!(p.menu.drag.is_none());
        p.stock.pins = vec!["Steam".into()];
        // Le temps qu'elle glisse jusqu'à la première place.
        p.wait(60);
        assert_eq!(p.click(pin(0)), open("Steam"));
    }

    #[test]
    fn asks_before_turning_off() {
        let mut p = Play::new();
        let at: Vec<(f32, f32)> = buttons(true).0.iter().map(|p| (p.x, p.y)).collect();
        let (off, restart, sleep, rest) = (at[0], at[1], at[2], at[3]);
        let (no, yes) = ((640.0 - 306.0 + 78.0, 448.0), (640.0 - 306.0 + 206.0, 448.0));
        assert!(p.click(off).is_empty() && p.menu.asking == Some(Power::Off));
        assert!(p.click(no).is_empty() && p.menu.asking.is_none());
        p.click(off);
        assert_eq!(p.click(yes), [Act::Power(Power::Off)]);
        p.click(restart);
        assert!(p.key(Key::Escape).is_empty() && p.menu.asking.is_none());
        p.click(restart);
        assert_eq!(p.click(yes), [Act::Power(Power::Restart)]);
        // La veille ne ferme rien : pas de question.
        assert_eq!(p.click(sleep), [Act::Power(Power::Sleep)]);
        assert_eq!(p.click(rest), [Act::Rest]);
    }

    /// Un clic compte toujours, même quand une image a pris trop de temps, ou quand le doigt s'attarde.
    #[test]
    fn hears_clicks_on_a_slow_computer() {
        let mut p = Play::new();
        let off = { let b = buttons(true).0; (b[0].x, b[0].y) };
        let no = (640.0 - 306.0 + 78.0, 448.0);
        assert!(p.burst(off, PointerButton::Primary).is_empty() && p.menu.asking == Some(Power::Off));
        assert!(p.burst(no, PointerButton::Primary).is_empty() && p.menu.asking.is_none());
        p.burst(pin(1), PointerButton::Secondary);
        assert!(p.menu.context.is_some());
        p.burst((560.0, 400.0), PointerButton::Primary);
        assert!(p.menu.context.is_none());
        assert_eq!(p.burst(pin(1), PointerButton::Primary), open("Brave"));
        p.button(off, PointerButton::Primary, true);
        p.time += 1.5;
        p.button(off, PointerButton::Primary, false);
        p.wait(2);
        assert!(p.menu.asking == Some(Power::Off));
    }

    fn thing(kind: Kind, id: &str, score: u32) -> Thing {
        Thing { app: App::new(id.into(), partout::shown(id.rsplit('\\').next().unwrap_or(id)).into(), None), kind, place: "Ailleurs".into(), score }
    }

    #[test]
    fn finds_more_than_applications() {
        let mut p = Play::new();
        p.stock.wide = true;
        let find = |t: &str| Act::Find(t.into());
        assert_eq!(p.write("hwi"), [find("h"), find("hw"), find("hwi")]);
        // Entrée est venue avant la réponse des disques : elle l'attend, au lieu de partir sur internet.
        assert!(p.key(Key::Enter).is_empty() && p.wait(3).is_empty());
        p.stock.more = More { asked: "hwi".into(), found: vec![thing(Kind::Program, "D:\\HWiNFO64.exe", 2), thing(Kind::File, "D:\\hwi.txt", 4)] };
        assert_eq!(p.wait(1), open("D:\\HWiNFO64.exe"));
        assert!(p.wait(3).is_empty(), "une seule fois");
        // Une lettre de plus : ce qui convient encore reste, en attendant mieux.
        assert_eq!(p.write("n"), [find("hwin")]);
        let kinds: Vec<Kind> = p.menu.answers(&p.stock).iter().map(|t| t.kind).collect();
        assert_eq!(kinds, [Kind::Program, Kind::Web]);
        // Rien de mieux n'est venu : au bout d'un moment, Entrée se contente de ce qu'il y a.
        p.key(Key::Enter);
        assert_eq!(p.wait(60), open("D:\\HWiNFO64.exe"));
        // Pressée trop tôt, et rien ne répond : elle ne part pas sur internet sans qu'on l'ait vu. Pressée de nouveau, si.
        p.menu.reset();
        p.write("zz");
        assert!(p.key(Key::Enter).is_empty());
        p.stock.more = More { asked: "zz".into(), found: vec![] };
        assert!(p.wait(60).is_empty());
        assert_eq!(p.key(Key::Enter), open("https://www.google.com/search?q=zz"));
    }

    #[test]
    fn puts_applications_first() {
        let mut p = Play::new();
        p.stock.wide = true;
        p.write("st");
        p.stock.more = More { asked: "st".into(), found: vec![thing(Kind::Program, "D:\\steam.lnk", 2), thing(Kind::Program, "D:\\stats.exe", 2), thing(Kind::Folder, "D:\\Stock", 6), thing(Kind::File, "D:\\stock.txt", 6)] };
        // Le raccourci d'une application déjà trouvée ne la répète pas.
        let names: Vec<String> = p.menu.answers(&p.stock).into_iter().map(|t| t.app.name).collect();
        assert_eq!(names, ["Steam", "OBS Studio", "stats", "Stock", "stock.txt", "Chercher « st » sur internet"]);
        assert_eq!(p.key(Key::Enter), open("Steam"));
        // Les flèches vont d'une sorte à l'autre, et la réponse choisie le reste quand la liste change.
        (0..2).for_each(|_| drop(p.key(Key::ArrowDown)));
        p.stock.more.found.insert(0, thing(Kind::Program, "D:\\st.exe", 0));
        p.wait(2);
        assert_eq!(p.key(Key::Enter), open("D:\\stats.exe"));
        (0..9).for_each(|_| drop(p.key(Key::ArrowDown)));
        assert_eq!(p.key(Key::Enter), open("https://www.google.com/search?q=st"));
        // Une version portable du même nom, si : c'est un autre logiciel.
        p.stock.more.found = vec![thing(Kind::Program, "D:\\steam.exe", 2)];
        assert!(p.menu.answers(&p.stock).iter().any(|t| t.app.id == "D:\\steam.exe"));
    }

    #[test]
    fn finds_settings_and_the_internet() {
        let mut p = Play::new();
        p.stock.wide = true;
        p.write("bluetooth");
        p.stock.more.asked = "bluetooth".into();
        assert_eq!(p.key(Key::Enter), open("ms-settings:bluetooth"));
        p.menu.reset();
        p.write("été à l'eau");
        p.stock.more.asked = "été à l'eau".into();
        assert_eq!(p.key(Key::Enter), open("https://www.google.com/search?q=%C3%A9t%C3%A9+%C3%A0+l%27eau"));
        // Sans cette recherche, rien ne part, et rien d'autre que les applications n'est proposé.
        p.menu.reset();
        p.stock.wide = false;
        assert!(p.write("bluetooth").is_empty() && p.key(Key::Enter).is_empty());
    }

    #[test]
    fn pins_what_windows_does_not_know() {
        let mut p = Play::new();
        p.stock.wide = true;
        p.write("rufus");
        p.stock.more = More { asked: "rufus".into(), found: vec![thing(Kind::Program, "D:\\rufus.exe", 0)] };
        p.wait(2);
        let row = (200.0, 115.0);
        p.press(row, PointerButton::Secondary);
        // Épingler, ouvrir en administrateur, montrer dans son dossier.
        let v = p.click((row.0 + 60.0, row.1 + 24.0));
        assert!(matches!(&v[..], [Act::Pins(v)] if v.last().unwrap() == "D:\\rufus.exe"), "{v:?}");
        p.press(row, PointerButton::Secondary);
        assert_eq!(p.click((row.0 + 60.0, row.1 + 60.0)), [Act::Open("D:\\rufus.exe".into(), true)]);
        p.press(row, PointerButton::Secondary);
        assert_eq!(p.click((row.0 + 60.0, row.1 + 96.0)), [Act::Show("D:\\rufus.exe".into())]);
        // Retenu, il se montre avec les autres épinglées, même quand la recherche est finie.
        p.stock.adopt("D:\\rufus.exe");
        p.stock.adopt("D:\\rufus.exe");
        p.stock.more = More::default();
        p.menu.reset();
        p.wait(2);
        assert_eq!(p.stock.extra.len(), 1);
        assert_eq!(p.click(pin(4)), open("D:\\rufus.exe"));
    }

    #[test]
    fn chooses_a_city() {
        let mut p = Play::new();
        assert!(p.click((200.0, 530.0)).is_empty() && p.menu.town);
        assert_eq!(p.write("lyo"), [Act::Seek("ly".into()), Act::Seek("lyo".into())]);
        assert!(p.key(Key::Enter).is_empty());
        let c = City { name: "Lyon".into(), latitude: 45.7, longitude: 4.8 };
        p.stock.towns = Some(Towns { asked: "lyo".into(), found: Some(vec![(c.clone(), "France".into())]) });
        p.wait(1);
        assert_eq!(p.key(Key::Enter), [Act::City(c)]);
        assert!(!p.menu.town && p.menu.query.is_empty());
        // Échap revient d'abord aux applications.
        p.click((200.0, 530.0));
        assert!(p.key(Key::Escape).is_empty() && !p.menu.town);
        assert_eq!(p.key(Key::Escape), [Act::Close]);
    }
}

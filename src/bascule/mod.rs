//! Alt + Tab en verre : les fenêtres ouvertes, leur aperçu, leur icône et leur nom, dans le même verre que le menu Démarrer.
//! Ici, ce qu'il montre et comment il réagit. Les aperçus sont vivants : Windows les pose derrière ce verre, qui se découpe autour d'eux.
#[cfg(not(windows))]
pub mod apercu;

use crate::menu::{ease, font, line, plate};
use crate::verre::{self, white};
use eframe::egui::{self, pos2, vec2, Align2, Color32, ColorImage, Id, Painter, Pos2, Rect, Sense, TextureHandle, TextureOptions, Ui, Vec2};
use std::collections::HashMap;
use std::sync::Arc;

/// Autour du panneau : la place de son ombre.
pub const AROUND: f32 = 48.0;
const PAD: f32 = 20.0;
const GAP: f32 = 8.0;
/// Dans une case : la marge, et la ligne de l'icône et du nom.
const IN: f32 = 9.0;
const HEAD: f32 = 30.0;
const ROUND: f32 = 26.0;
const TILE: f32 = 17.0;
const VIEW: f32 = 10.0;
/// La hauteur d'un aperçu : la plus grande, et la plus petite quand il y a beaucoup de fenêtres.
const TALL: f32 = 172.0;
const SMALL: f32 = 40.0;

/// Une fenêtre ouverte.
#[derive(Clone, Debug, Default)]
pub struct Opened {
    pub id: isize,
    pub name: String,
    pub icon: Option<Arc<ColorImage>>,
    pub size: Vec2,
}

/// La rangée de chaque case, quand elles se suivent sur cette largeur.
fn wrap(cells: &[f32], wide: f32) -> Vec<usize> {
    let (mut row, mut x) = (0, 0.0f32);
    cells
        .iter()
        .map(|c| {
            if x > 0.0 && x + GAP + c > wide + 0.01 {
                (row, x) = (row + 1, 0.0);
            }
            x += if x > 0.0 { GAP + c } else { *c };
            row
        })
        .collect()
}

/// Où va chaque fenêtre dans le panneau.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    pub size: Vec2,
    /// Sa case, et son aperçu dedans.
    pub tiles: Vec<Rect>,
    pub views: Vec<Rect>,
    /// Sa rangée.
    rows: Vec<usize>,
}
impl Default for Layout {
    fn default() -> Layout {
        Layout { size: Vec2::ZERO, tiles: vec![], views: vec![], rows: vec![] }
    }
}
impl Layout {
    /// Les aperçus les plus grands qui tiennent dans cette place.
    pub fn new(windows: &[Vec2], most: Vec2) -> Layout {
        let mut tall = TALL;
        loop {
            let l = Layout::with(windows, tall, most.x - 2.0 * PAD);
            if l.size.y <= most.y || tall <= SMALL {
                return l;
            }
            tall = (tall - 4.0).max(SMALL);
        }
    }
    fn with(windows: &[Vec2], tall: f32, wide: f32) -> Layout {
        let views: Vec<Vec2> = windows
            .iter()
            .map(|w| {
                let w = w.max(vec2(1.0, 1.0));
                // Jamais plus grand que la fenêtre elle-même, ni démesurément large.
                w * (tall / w.y).min(tall * 1.9 / w.x).min(1.0)
            })
            .collect();
        let cells: Vec<f32> = views.iter().map(|v| v.x.max(tall * 0.8).max(92.0) + 2.0 * IN).collect();
        // Combien de rangées il faut, puis la largeur la plus serrée qui en donne autant : elles se remplissent pareil.
        let mut rows = wrap(&cells, wide);
        let count = rows.last().copied();
        let (mut least, mut most) = (cells.iter().copied().fold(0.0, f32::max), wide);
        for _ in 0..12 {
            let mid = (least + most) / 2.0;
            let r = wrap(&cells, mid);
            if r.last().copied() == count {
                (most, rows) = (mid, r);
            } else {
                least = mid;
            }
        }
        let mut long = vec![0.0f32; count.map_or(1, |r| r + 1)];
        for (c, r) in cells.iter().zip(&rows) {
            long[*r] += if long[*r] > 0.0 { GAP + c } else { *c };
        }
        let high = tall + HEAD + 2.0 * IN;
        let size = vec2(long.iter().copied().fold(0.0, f32::max) + 2.0 * PAD, long.len() as f32 * (high + GAP) - GAP + 2.0 * PAD);
        let (mut tiles, mut boxes, mut last, mut x) = (vec![], vec![], usize::MAX, 0.0);
        for ((v, r), cell) in views.iter().zip(&rows).zip(&cells) {
            if *r != last {
                (last, x) = (*r, (size.x - long[*r]) / 2.0);
            }
            let t = Rect::from_min_size(pos2(x, PAD + *r as f32 * (high + GAP)), vec2(*cell, high));
            let area = Rect::from_min_max(t.min + vec2(IN, IN + HEAD), t.max - vec2(IN, IN));
            boxes.push(Rect::from_center_size(area.center(), *v));
            tiles.push(t);
            x += t.width() + GAP;
        }
        Layout { size, tiles, views: boxes, rows }
    }
    /// La plus proche dans la rangée d'au-dessus ou d'en dessous.
    fn leap(&self, from: usize, down: bool) -> usize {
        let Some(row) = self.rows.get(from) else { return from };
        let n = self.rows.last().map_or(1, |r| r + 1);
        let to = if down { (row + 1) % n } else { (row + n - 1) % n };
        let x = self.tiles[from].center().x;
        (0..self.rows.len()).filter(|i| self.rows[*i] == to).min_by(|a, b| (self.tiles[*a].center().x - x).abs().total_cmp(&(self.tiles[*b].center().x - x).abs())).unwrap_or(from)
    }
}

/// Un pas, d'une touche.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Next,
    Back,
    Up,
    Down,
}

#[derive(Default)]
pub struct Bascule {
    pub windows: Vec<Opened>,
    pub chosen: usize,
    pub layout: Layout,
    /// Le cadre de la fenêtre choisie : il glisse de l'une à l'autre.
    frame: Option<Rect>,
    /// Ce qu'il y a derrière la fenêtre, déjà flou.
    pub back: Option<TextureHandle>,
    icons: HashMap<isize, TextureHandle>,
    mouse: Pos2,
    glow: f32,
}

impl Bascule {
    /// S'ouvre sur ces fenêtres, la plus récente d'abord. `most` : la place du panneau.
    pub fn open(&mut self, windows: Vec<Opened>, most: Vec2) {
        self.icons.retain(|id, _| windows.iter().any(|w| w.id == *id));
        (self.windows, self.chosen, self.glow) = (windows, 0, 0.0);
        self.fit(most);
    }
    /// Se range dans cette place, qui a pu changer.
    pub fn fit(&mut self, most: Vec2) {
        self.layout = Layout::new(&self.windows.iter().map(|w| w.size).collect::<Vec<_>>(), most);
        self.frame = None;
    }
    pub fn step(&mut self, s: Step) {
        let n = self.windows.len();
        if n > 0 {
            self.chosen = match s {
                Step::Next => (self.chosen + 1) % n,
                Step::Back => (self.chosen + n - 1) % n,
                Step::Up => self.layout.leap(self.chosen, false),
                Step::Down => self.layout.leap(self.chosen, true),
            };
        }
    }
    /// Une icône arrivée plus tard.
    pub fn dress(&mut self, id: isize, icon: Arc<ColorImage>) {
        if let Some(w) = self.windows.iter_mut().find(|w| w.id == id) {
            w.icon = Some(icon);
            self.icons.remove(&id);
        }
    }

    /// Le dessine. `shown` va de 0 à 1 pendant l'ouverture, `view` pose un aperçu. Renvoie la fenêtre cliquée.
    pub fn show(&mut self, ui: &mut Ui, shown: f32, view: impl Fn(&Painter, usize, Rect, f32)) -> Option<usize> {
        let (window, mut clicked) = (ui.max_rect(), None);
        ui.set_opacity(shown);
        let r = Rect::from_min_size(window.min + vec2(AROUND, AROUND), self.layout.size);
        let at = ui.ctx().pointer_latest_pos().filter(|p| r.contains(*p));
        if let Some(p) = at {
            self.mouse = p;
        }
        let mut glow = self.glow * 100.0;
        ease(ui.ctx(), &mut glow, if at.is_some() { 100.0 } else { 0.0 }, 11.0);
        self.glow = glow / 100.0;
        let p = ui.painter().clone();
        plate(&p, self.back.as_ref(), window, r, ROUND, 0.74);
        p.add(verre::halo(r, ROUND, self.mouse, 200.0, 0.13 * self.glow));
        p.add(verre::rim(r, ROUND, 1.0));
        p.add(verre::glint(r, ROUND, self.mouse, 180.0, 0.80 * self.glow));

        let to = r.min.to_vec2();
        if let Some(goal) = self.layout.tiles.get(self.chosen).map(|t| t.translate(to)) {
            let mut f = self.frame.unwrap_or(goal);
            for (a, b) in [(&mut f.min.x, goal.min.x), (&mut f.min.y, goal.min.y), (&mut f.max.x, goal.max.x), (&mut f.max.y, goal.max.y)] {
                ease(ui.ctx(), a, b, 26.0);
            }
            self.frame = Some(f);
            // Une lueur autour, puis la case elle-même, plus claire que le verre.
            for i in 1..=5 {
                p.rect_filled(f.expand(i as f32 * 1.5), TILE + i as f32 * 1.5, white(0.014));
            }
            p.rect_filled(f, TILE, white(0.150));
            p.add(verre::rim(f, TILE, 2.2));
        }
        for (i, w) in self.windows.iter().enumerate() {
            let (tile, v) = (self.layout.tiles[i].translate(to), self.layout.views[i].translate(to));
            let resp = ui.interact(tile, Id::unique(("fenêtre", w.id)), Sense::click());
            let k = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.11);
            if resp.clicked() {
                clicked = Some(i);
            }
            if k > 0.004 && i != self.chosen {
                p.rect_filled(tile, TILE, white(0.075 * k));
                p.add(verre::rim(tile, TILE, 1.0 * k));
            }
            // L'icône et le nom, sur une ligne.
            let mid = tile.top() + IN + HEAD / 2.0 - 4.0;
            let badge = Rect::from_center_size(pos2(tile.left() + IN + 12.0, mid), vec2(20.0, 20.0));
            if !self.icons.contains_key(&w.id) {
                if let Some(c) = &w.icon {
                    let o = TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..TextureOptions::LINEAR };
                    self.icons.insert(w.id, ui.ctx().load_texture(format!("fenêtre {}", w.id), c.clone(), o));
                }
            }
            match self.icons.get(&w.id) {
                Some(t) => drop(p.image(t.id(), badge, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE)),
                None => {
                    p.rect_filled(badge.shrink(1.0), 5.0, white(0.13));
                    let first = w.name.chars().next().unwrap_or(' ').to_uppercase().to_string();
                    p.text(badge.center(), Align2::CENTER_CENTER, first, font(10.5, true), white(0.8));
                }
            }
            let left = badge.right() + 8.0;
            let ink = if i == self.chosen { crate::ui::TEXT } else { crate::ui::TEXT.gamma_multiply(0.80) };
            let g = line(ui, &w.name, 13.0, i == self.chosen, ink, tile.right() - IN - 2.0 - left);
            p.galley(pos2(left, mid - g.size().y / 2.0), g, ink);
            view(&p, i, v, VIEW);
            if i != self.chosen {
                p.rect_filled(v, VIEW, Color32::from_black_alpha((46.0 * (1.0 - 0.7 * k)) as u8));
            }
            p.add(verre::rim(v, VIEW, 0.95));
        }
        clicked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn many(n: usize) -> Vec<Vec2> {
        [vec2(1920.0, 1040.0), vec2(1280.0, 800.0), vec2(420.0, 760.0), vec2(300.0, 160.0), vec2(2560.0, 700.0)].into_iter().cycle().take(n).collect()
    }

    #[test]
    fn fits_any_number_of_windows() {
        let most = vec2(1650.0, 860.0);
        let mut last = f32::MAX;
        for n in 1..=90 {
            let l = Layout::new(&many(n), most);
            assert!(l.size.x <= most.x && l.size.y <= most.y, "{n} fenêtres : {:?}", l.size);
            let inside = Rect::from_min_size(Pos2::ZERO, l.size);
            for (i, (t, v)) in l.tiles.iter().zip(&l.views).enumerate() {
                assert!(inside.contains_rect(*t) && t.contains_rect(*v), "{n} fenêtres, la {i}");
                assert!(l.tiles[..i].iter().all(|o| !o.shrink(0.5).intersects(*t)), "{n} fenêtres, la {i} en recouvre une autre");
                // L'aperçu garde les proportions de la fenêtre, et ne la dépasse jamais.
                let w = many(n)[i];
                assert!((v.width() / v.height() - w.x / w.y).abs() < 0.02 && v.width() <= w.x + 0.1);
            }
            // Plus il y en a, plus elles sont petites, jamais l'inverse.
            let tall = l.views[0].height();
            assert!(tall <= last + 0.01);
            last = tall;
        }
        // Six fenêtres pareilles font deux rangées de trois, pas cinq et une.
        assert_eq!(Layout::new(&[vec2(1600.0, 900.0); 6], most).rows, [0, 0, 0, 1, 1, 1]);
        assert_eq!(Layout::new(&[vec2(1600.0, 900.0); 4], most).rows, [0; 4]);
        // Un petit écran tient encore une dizaine de fenêtres lisibles.
        let l = Layout::new(&many(10), vec2(900.0, 620.0));
        assert!(l.size.y <= 620.0 && l.views[0].height() > 60.0);
    }

    #[test]
    fn goes_around_with_the_keys() {
        let mut b = Bascule::default();
        b.open((0..9).map(|i| Opened { id: i, name: i.to_string(), size: vec2(1600.0, 900.0), icon: None }).collect(), vec2(1650.0, 860.0));
        b.step(Step::Next);
        assert_eq!(b.chosen, 1);
        b.step(Step::Back);
        b.step(Step::Back);
        assert_eq!(b.chosen, 8);
        b.step(Step::Next);
        assert_eq!(b.chosen, 0);
        // De rangée en rangée, on revient d'où l'on est parti.
        let rows = b.layout.rows.last().unwrap() + 1;
        assert!(rows > 1);
        (0..rows).for_each(|_| b.step(Step::Down));
        assert_eq!(b.layout.rows[b.chosen], 0);
        b.step(Step::Up);
        assert_eq!(b.layout.rows[b.chosen], rows - 1);
        // Sans aucune fenêtre, rien ne bouge.
        b.open(vec![], vec2(1650.0, 860.0));
        b.step(Step::Next);
        b.step(Step::Down);
        assert_eq!(b.chosen, 0);
    }
}

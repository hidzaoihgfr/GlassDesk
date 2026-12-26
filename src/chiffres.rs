//! L'heure et la date de l'écran de veille. Pour chaque point, la distance au bord des lettres : le verre s'y arrondit comme une goutte,
//! et un chiffre peut se fondre dans le suivant.
use skrifa::instance::{Location, Size};
use skrifa::outline::{DrawSettings, OutlinePen};
use skrifa::{FontRef, MetadataProvider};

/// Le champ, en points, et la hauteur d'un chiffre dedans. Les mêmes que dans `scenes/veille.wgsl`.
pub const WIDE: usize = 1024;
pub const HIGH: usize = 416;
const DIGIT: f32 = 240.0;
/// La date tient dans une bande en haut du champ : sa hauteur, et la taille de ses lettres.
const BAND: usize = 96;
const LETTER: f32 = 60.0;
/// Au-delà de cette distance, peu importe laquelle.
const FAR: f32 = 64.0;

type P = [f32; 2];

/// Le contour d'une lettre, en petits traits.
#[derive(Default)]
struct Lines {
    all: Vec<[P; 2]>,
    first: P,
    last: P,
}
impl Lines {
    fn to(&mut self, p: P) {
        if p != self.last {
            self.all.push([self.last, p]);
        }
        self.last = p;
    }
    /// Une courbe, coupée en traits d'environ deux points de long.
    fn bend(&mut self, all: &[P], at: impl Fn(f32) -> P) {
        let long: f32 = all.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1])).sum();
        let n = (long / 2.0).ceil().clamp(2.0, 60.0) as usize;
        (1..=n).for_each(|i| self.to(at(i as f32 / n as f32)));
    }
}
impl OutlinePen for Lines {
    fn move_to(&mut self, x: f32, y: f32) {
        (self.first, self.last) = ([x, y], [x, y]);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.to([x, y]);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let (a, b, c) = (self.last, [x1, y1], [x, y]);
        self.bend(&[a, b, c], |t| [0, 1].map(|i| (1.0 - t) * (1.0 - t) * a[i] + 2.0 * t * (1.0 - t) * b[i] + t * t * c[i]));
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let (a, b, c, d) = (self.last, [x1, y1], [x2, y2], [x, y]);
        self.bend(&[a, b, c, d], |t| {
            let u = 1.0 - t;
            [0, 1].map(|i| u * u * u * a[i] + 3.0 * u * u * t * b[i] + 3.0 * u * t * t * c[i] + t * t * t * d[i])
        });
    }
    fn close(&mut self) {
        self.to(self.first);
    }
}

/// Les traits d'un texte centré dans un champ, l'axe des hauteurs vers le bas.
fn text(font: &FontRef, at: &Location, words: &str, em: f32, middle: P, clock: bool) -> Vec<[P; 2]> {
    let (map, glyphs, size) = (font.charmap(), font.outline_glyphs(), Size::new(em));
    let metrics = font.glyph_metrics(size, at);
    let draw = |c: char| {
        let g = map.map(c).unwrap_or_default();
        let mut l = Lines::default();
        if let Some(o) = glyphs.get(g) {
            let _ = o.draw(DrawSettings::unhinted(size, at), &mut l);
        }
        (l.all, metrics.advance_width(g).unwrap_or(em * 0.5))
    };
    let span = |v: &[[P; 2]]| v.iter().flatten().fold((f32::MAX, f32::MIN), |(a, b), p| (a.min(p[1]), b.max(p[1])));
    // Les chiffres se centrent sur leur propre hauteur, et les deux points se mettent au milieu d'eux.
    let (low, top) = if clock { span(&draw('0').0) } else { (0.0, font.metrics(size, at).x_height.unwrap_or(em * 0.5)) };
    let half = (low + top) / 2.0;
    let mut letters: Vec<_> = words.chars().map(|c| (c, draw(c), 0.0)).collect();
    if clock {
        // Un 1 est plus étroit qu'un 0 dans bien des polices : chaque chiffre a la même place, et rien ne bouge d'une minute à l'autre.
        let cell = draw('0').1;
        for (_, (_, wide), before) in letters.iter_mut().filter(|l| l.0.is_ascii_digit()) {
            (*before, *wide) = ((cell - *wide) / 2.0, cell);
        }
    }
    let mut x = middle[0] - letters.iter().map(|l| l.1 .1).sum::<f32>() / 2.0;
    let mut v = vec![];
    for (c, (lines, wide), before) in letters {
        let up = if clock && c == ':' && !lines.is_empty() {
            let (a, b) = span(&lines);
            half - (a + b) / 2.0
        } else {
            0.0
        };
        v.extend(lines.iter().map(|l| l.map(|p| [x + before + p[0], middle[1] - (p[1] + up - half)])));
        x += wide;
    }
    v
}

/// La distance de chaque point au bord : négative dans les lettres.
fn field(lines: &[[P; 2]], high: usize) -> Vec<f32> {
    let mut d = vec![FAR * FAR; WIDE * high];
    for [a, b] in lines {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let long = (dx * dx + dy * dy).max(1e-9);
        let x = |v: f32| v.clamp(0.0, WIDE as f32) as usize;
        let y = |v: f32| v.clamp(0.0, high as f32) as usize;
        for j in y(a[1].min(b[1]) - FAR)..y(a[1].max(b[1]) + FAR + 1.0) {
            let py = j as f32 + 0.5 - a[1];
            for i in x(a[0].min(b[0]) - FAR)..x(a[0].max(b[0]) + FAR + 1.0) {
                let px = i as f32 + 0.5 - a[0];
                let t = ((px * dx + py * dy) / long).clamp(0.0, 1.0);
                let (ex, ey) = (px - t * dx, py - t * dy);
                let e = ex * ex + ey * ey;
                let k = &mut d[j * WIDE + i];
                *k = k.min(e);
            }
        }
    }
    let mut cuts: Vec<(f32, i32)> = vec![];
    for j in 0..high {
        let y = j as f32 + 0.5;
        cuts.clear();
        for [a, b] in lines {
            if (a[1] <= y) != (b[1] <= y) {
                cuts.push((a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]), if b[1] > a[1] { 1 } else { -1 }));
            }
        }
        cuts.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (mut turns, mut next) = (0, cuts.iter().peekable());
        for i in 0..WIDE {
            while next.peek().is_some_and(|c| c.0 < i as f32 + 0.5) {
                turns += next.next().unwrap().1;
            }
            let k = &mut d[j * WIDE + i];
            *k = k.sqrt() * if turns != 0 { -1.0 } else { 1.0 };
        }
    }
    d
}

/// Arrondit un peu tous les angles, comme le ferait un liquide.
fn soften(d: &mut Vec<f32>, high: usize, r: usize) {
    let n = (2 * r + 1) as f32;
    let mut to = d.clone();
    for _ in 0..2 {
        for (wide, count, along, across) in [(WIDE, high, 1, WIDE), (high, WIDE, WIDE, 1)] {
            for c in 0..count {
                let at = |i: isize| c * across + i.clamp(0, wide as isize - 1) as usize * along;
                let mut s: f32 = (-(r as isize)..=r as isize).map(|i| d[at(i)]).sum();
                for i in 0..wide as isize {
                    to[at(i)] = s / n;
                    s += d[at(i + r as isize + 1)] - d[at(i - r as isize)];
                }
            }
            std::mem::swap(d, &mut to);
        }
    }
}

/// Une police, et ses réglages : l'épaisseur des lettres.
pub struct Face {
    data: Vec<u8>,
    at: Location,
}
impl Face {
    fn new(data: Vec<u8>, weight: f32) -> Option<Face> {
        let at = FontRef::from_index(&data, 0).ok()?.axes().location([("wght", weight), ("opsz", 36.0)]);
        Some(Face { data, at })
    }
    fn first(files: &[&str], weight: f32) -> Option<Face> {
        files.iter().find_map(|f| Face::new(std::fs::read(f).ok()?, weight))
    }
}

/// Les polices de l'heure et de la date : celles de Windows 11, sinon celles de Windows, sinon celle de GlassDesk.
pub struct Faces {
    clock: Face,
    date: Face,
}
impl Faces {
    pub fn load() -> Option<Faces> {
        let ours = |weight| {
            let all = eframe::egui::FontDefinitions::default();
            let f: &dyn AsRef<[u8]> = &*all.font_data.get("Ubuntu-Light")?.font;
            Face::new(f.as_ref().to_vec(), weight)
        };
        #[cfg(windows)]
        let (clock, date): (&[&str], &[&str]) = (&["C:\\Windows\\Fonts\\SegUIVar.ttf", "C:\\Windows\\Fonts\\seguisb.ttf", "C:\\Windows\\Fonts\\segoeui.ttf"], &["C:\\Windows\\Fonts\\SegUIVar.ttf", "C:\\Windows\\Fonts\\segoeui.ttf"]);
        #[cfg(not(windows))]
        let (clock, date): (&[&str], &[&str]) = (&["/usr/share/fonts/opentype/inter/InterDisplay-SemiBold.otf"], &["/usr/share/fonts/opentype/inter/InterDisplay-Medium.otf"]);
        Some(Faces { clock: Face::first(clock, 650.0).or_else(|| ours(650.0))?, date: Face::first(date, 480.0).or_else(|| ours(480.0))? })
    }

    /// L'heure, en gouttes. Distances comptées en hauteurs de chiffre.
    pub fn clock(&self, words: &str) -> Vec<f32> {
        let Ok(font) = FontRef::from_index(&self.clock.data, 0) else { return vec![FAR / DIGIT; WIDE * HIGH] };
        // La taille se règle sur la hauteur du zéro.
        let tall = text(&font, &self.clock.at, "0", 100.0, [0.0, 0.0], true).iter().flatten().fold(0.0f32, |m, p| m.max(p[1])) * 2.0;
        let lines = text(&font, &self.clock.at, words, 100.0 * DIGIT / tall.max(1.0), [WIDE as f32 / 2.0, HIGH as f32 / 2.0], true);
        let mut d = field(&lines, HIGH);
        soften(&mut d, HIGH, 7);
        d.iter_mut().for_each(|d| *d /= DIGIT);
        d
    }
    /// La date, dans sa bande. Distances comptées en points.
    pub fn date(&self, words: &str) -> Vec<f32> {
        let Ok(font) = FontRef::from_index(&self.date.data, 0) else { return vec![FAR; WIDE * BAND] };
        field(&text(&font, &self.date.at, words, LETTER, [WIDE as f32 / 2.0, BAND as f32 / 2.0], false), BAND)
    }
}

/// L'heure qu'il est, celle d'avant et la date, rangées ensemble pour la carte graphique.
pub fn together(now: &[f32], before: &[f32], date: &[f32]) -> Vec<[f32; 4]> {
    (0..WIDE * HIGH).map(|i| [now[i], before[i], date.get(i).copied().unwrap_or(FAR), 0.0]).collect()
}

/// Où est l'heure à ce moment, de 0 à 1 dans les deux sens : elle se promène si lentement qu'on ne la voit pas bouger, et ne marque pas
/// l'écran. `half` : la moitié de sa place, dans les mêmes unités.
pub fn wander(t: f32, half: P) -> P {
    let one = |long: f32, from: f32, half: f32, far: f32| 0.5 + (0.5 - half - 0.04).clamp(0.0, far) * (t / long * std::f32::consts::TAU + from).sin();
    [one(780.0, 0.0, half[0], 0.16), one(500.0, 0.0, half[1], 0.17)]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draws_digits_as_drops() {
        let f = Faces::load().unwrap();
        let d = f.clock("00:00");
        // Le milieu d'un zéro est vide, son trait est plein, et loin de tout il n'y a rien.
        let inside = d.iter().filter(|d| **d < 0.0).count() as f32 / d.len() as f32;
        assert!((0.10..0.45).contains(&inside), "{inside}");
        assert!(d[0] > 0.1 && d.iter().all(|d| d.abs() < 0.3));
        // Les deux points sont au milieu, l'un au-dessus de l'autre.
        let at = |x: usize, y: usize| d[y * WIDE + x];
        let column: Vec<bool> = (0..HIGH).map(|y| at(WIDE / 2, y) < 0.0).collect();
        let dots = column.windows(2).filter(|w| !w[0] && w[1]).count();
        let middle = column.iter().enumerate().filter(|c| *c.1).map(|c| c.0 as f32).sum::<f32>() / column.iter().filter(|c| **c).count() as f32;
        assert!(dots == 2 && (middle - HIGH as f32 / 2.0).abs() < 3.0, "{dots} points, milieu {middle}");
        assert!(f.date("mercredi 30 septembre").iter().any(|d| *d < -1.0));
        assert!(f.clock("11:11") != d);
    }

    #[test]
    fn wanders_slowly_and_stays_on_screen() {
        let half = [0.24, 0.20];
        let mut last = wander(0.0, half);
        let (mut low, mut high) = (last, last);
        for t in 1..8000 {
            let p = wander(t as f32, half);
            for i in 0..2 {
                assert!(p[i] - half[i] > 0.02 && p[i] + half[i] < 0.98);
                // Jamais plus de cinq points par seconde sur un écran de 1920.
                assert!((p[i] - last[i]).abs() < 0.0026);
                (low[i], high[i]) = (low[i].min(p[i]), high[i].max(p[i]));
            }
            last = p;
        }
        // Assez loin pour que les mêmes points ne restent pas allumés.
        assert!(high[0] - low[0] > 0.25 && high[1] - low[1] > 0.25);
        // Un écran presque trop petit : elle reste au milieu.
        assert_eq!(wander(300.0, [0.49, 0.49]), [0.5, 0.5]);
    }
}

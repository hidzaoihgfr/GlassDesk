//! Où poser la musique dans la barre, et où se trouve chaque chose à l'intérieur. Tout est en points.
use crate::groupe::Item;

/// Bord et côté de la pochette, largeur d'un bouton, et marge de part et d'autre de la ligne d'avancée.
/// Des nombres entiers : sur un écran ordinaire, tout tombe pile sur les points et reste net.
pub const PAD: f32 = 6.0;
pub const COVER: f32 = 32.0;
pub const KEY: f32 = 30.0;
pub const LINE: f32 = 13.0;
/// Espace avec le bord de l'écran, et avec les autres bulles.
const EDGE: f32 = 8.0;
const GAP: f32 = 10.0;

/// Où commence chaque chose, depuis le bord gauche de la bulle.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Plan {
    pub text: Option<f32>,
    pub keys: f32,
    pub time: Option<f32>,
    pub wide: f32,
}

/// `tight` : 0 pour tout montrer, 1 sans le temps, 2 sans les textes non plus.
pub fn plan(text: f32, time: f32, tight: usize) -> Plan {
    let mut p = Plan::default();
    let mut x = PAD + COVER;
    if tight < 2 {
        p.text = Some(x + 10.0);
        x += 10.0 + text;
    }
    p.keys = x + 8.0;
    x = p.keys + 3.0 * KEY;
    if tight < 1 && time > 0.0 {
        p.time = Some(x + 6.0);
        x += 6.0 + time + 8.0;
    }
    p.wide = x + PAD;
    p
}

/// Où poser une bulle de l'une de ces largeurs, la première qui tient : à gauche des applications, sinon juste avant l'horloge.
/// `apps` : leur îlot. `right` : où commencent les icônes de droite. Renvoie aussi laquelle.
pub fn room(items: &[Item], apps: (f32, f32), right: f32, wants: &[f32]) -> Option<(f32, usize)> {
    // La météo de Windows se range d'un côté ou de l'autre. Le reste, sans bouton, ne montre rien.
    let buttons = || items.iter().filter(|i| i.kind.ends_with("Button"));
    let fits = |from: f32, to: f32| wants.iter().position(|w| *w <= to - from);
    let from = buttons().filter(|i| i.right <= apps.0 + 8.0).map(|i| i.right + GAP).fold(EDGE, f32::max);
    if let Some(n) = fits(from, apps.0 - GAP) {
        return Some((from, n));
    }
    let to = buttons().filter(|i| i.left >= apps.1 - 8.0).map(|i| i.left).fold(right, f32::min) - GAP;
    fits(apps.1 + GAP, to).map(|n| (to - wants[n], n))
}

/// Ce qui se touche.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Spot {
    /// La pochette et le titre : ouvrir le lecteur.
    Cover,
    Previous,
    Toggle,
    Next,
    /// La ligne d'avancée, de 0 à 1.
    Line(f32),
}

pub fn spot(p: &Plan, high: f32, x: f32, y: f32) -> Option<Spot> {
    if !(0.0..=p.wide).contains(&x) || !(0.0..=high).contains(&y) {
        return None;
    }
    if y > high - 8.0 {
        return Some(Spot::Line(((x - LINE) / (p.wide - 2.0 * LINE)).clamp(0.0, 1.0)));
    }
    match ((x - p.keys) / KEY).floor() as i32 {
        0 => Some(Spot::Previous),
        1 => Some(Spot::Toggle),
        2 => Some(Spot::Next),
        n if n < 0 => Some(Spot::Cover),
        _ => None,
    }
}

/// Une durée en secondes, comme on la lit : 4:18, ou 1:02:03.
pub fn clock(s: f64) -> String {
    let s = s.max(0.0) as u64;
    let (h, m, s) = (s / 3600, s / 60 % 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m}:{s:02}") }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(kind: &str, left: f32, wide: f32) -> Item {
        Item { kind: kind.into(), left, right: left + wide }
    }
    const WANTS: [f32; 3] = [330.0, 250.0, 145.0];

    #[test]
    fn sits_on_the_left() {
        let v = [at("Taskbar.ExperienceToggleButton", 763.0, 44.0), at("Taskbar.TaskListButton", 807.0, 44.0)];
        assert_eq!(room(&v, (757.0, 857.0), 1600.0, &WANTS), Some((8.0, 0)));
        // Plus d'applications ouvertes : elle se fait plus petite.
        assert_eq!(room(&v, (300.0, 1500.0), 1600.0, &WANTS), Some((8.0, 1)));
        assert_eq!(room(&v, (200.0, 1500.0), 1600.0, &WANTS), Some((8.0, 2)));
        // Plus de place nulle part.
        assert_eq!(room(&v, (100.0, 1500.0), 1600.0, &WANTS), None);
    }

    #[test]
    fn leaves_the_weather_alone() {
        let v = [at("Taskbar.AugmentedEntryPointButton", 0.0, 160.0), at("Taskbar.TaskListButton", 807.0, 44.0)];
        assert_eq!(room(&v, (757.0, 857.0), 1600.0, &WANTS), Some((170.0, 0)));
        // Un élément sans bouton ne prend pas de place.
        let v = [at("Taskbar.TaskbarExtensionElement", 0.0, 700.0)];
        assert_eq!(room(&v, (757.0, 857.0), 1600.0, &WANTS), Some((8.0, 0)));
    }

    #[test]
    fn goes_next_to_the_clock_when_apps_are_on_the_left() {
        let v = [at("Taskbar.TaskListButton", 8.0, 44.0)];
        assert_eq!(room(&v, (2.0, 400.0), 1600.0, &WANTS), Some((1260.0, 0)));
        let v = [at("Taskbar.TaskListButton", 8.0, 44.0), at("Taskbar.AugmentedEntryPointButton", 1440.0, 160.0)];
        assert_eq!(room(&v, (2.0, 400.0), 1600.0, &WANTS), Some((1100.0, 0)));
    }

    #[test]
    fn puts_everything_in_order() {
        let p = plan(80.0, 60.0, 0);
        let (text, time) = (p.text.unwrap(), p.time.unwrap());
        assert!(COVER < text && text + 80.0 < p.keys && p.keys + 3.0 * KEY < time && time + 60.0 < p.wide, "{p:?}");
        let (b, c) = (plan(80.0, 60.0, 1), plan(80.0, 60.0, 2));
        assert!(b.time.is_none() && b.text.is_some() && c.text.is_none() && c.wide < b.wide && b.wide < p.wide);
        // Durée inconnue : pas de temps, et pas de trou.
        assert_eq!(plan(80.0, 0.0, 0), b);
    }

    #[test]
    fn finds_what_is_under_the_mouse() {
        let p = plan(80.0, 60.0, 0);
        let on = |x, y| spot(&p, 44.0, x, y);
        assert_eq!(on(20.0, 20.0), Some(Spot::Cover));
        assert_eq!(on(p.keys + 5.0, 20.0), Some(Spot::Previous));
        assert_eq!(on(p.keys + KEY + 5.0, 20.0), Some(Spot::Toggle));
        assert_eq!(on(p.keys + 2.0 * KEY + 5.0, 20.0), Some(Spot::Next));
        assert_eq!(on(p.time.unwrap() + 5.0, 20.0), None);
        assert_eq!(on(p.wide / 2.0, 40.0), Some(Spot::Line(0.5)));
        assert_eq!(on(2.0, 40.0), Some(Spot::Line(0.0)));
        assert_eq!((on(-1.0, 20.0), on(p.wide + 1.0, 20.0)), (None, None));
    }

    #[test]
    fn reads_like_a_clock() {
        assert_eq!([clock(0.0), clock(107.9), clock(258.0), clock(3723.0), clock(-3.0)], ["0:00", "1:47", "4:18", "1:02:03", "0:00"]);
    }
}

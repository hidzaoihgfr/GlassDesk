//! Les petits dessins du menu : lecture, veille, arrêt, et le ciel.
use super::meteo::Sky;
use crate::verre::white;
use eframe::egui::{vec2, Color32, Mesh, Painter, Pos2, Rect, Shape, Stroke};
use std::f32::consts::{PI, TAU};

fn arc(c: Pos2, r: f32, from: f32, to: f32) -> Vec<Pos2> {
    (0..=28).map(|i| from + (to - from) * i as f32 / 28.0).map(|a| c + vec2(a.cos(), a.sin()) * r).collect()
}

/// Un croissant de lune : l'arc du dehors, et celui du dedans dans le même sens.
fn moon(c: Pos2, r: f32, lean: f32) -> (Vec<Pos2>, Vec<Pos2>) {
    // Un cercle, mordu par un autre plus petit et décalé.
    let (far, small) = (r * 0.55, r * 0.82);
    let a = ((r * r + far * far - small * small) / (2.0 * r * far)).acos();
    let b = ((r * a.cos() - far) / small).acos();
    (arc(c, r, lean + a, lean + TAU - a), arc(c + vec2(lean.cos(), lean.sin()) * far, small, lean + b, lean + TAU - b))
}

pub fn magnifier(p: &Painter, c: Pos2, ink: Color32) {
    let s = Stroke::new(1.9, ink);
    p.circle_stroke(c - vec2(1.3, 1.3), 5.6, s);
    p.line_segment([c + vec2(3.0, 3.0), c + vec2(7.0, 7.0)], s);
}
/// `kind` : 0 veille, 1 redémarrer, 2 éteindre, 3 écran de veille.
pub fn power(p: &Painter, c: Pos2, kind: usize, ink: Color32) {
    let s = Stroke::new(1.7, ink);
    match kind {
        0 => {
            let (mut v, w) = moon(c + vec2(-0.6, 0.6), 7.0, -PI / 4.0);
            v.extend(w.into_iter().rev());
            p.add(Shape::closed_line(v, s));
        }
        1 => {
            let k = 0.70;
            let mut v = arc(c, 9.0 * k, 0.0, TAU - 0.84);
            v.push(c + vec2(9.0, -4.0) * k);
            p.add(Shape::line(v, s));
            p.add(Shape::line([(9.0, -9.0), (9.0, -4.0), (4.0, -4.0)].map(|(x, y)| c + vec2(x, y) * k).to_vec(), s));
        }
        3 => {
            // Un écran sur son pied, et l'heure dedans.
            p.rect_stroke(Rect::from_center_size(c + vec2(0.0, -1.3), vec2(16.0, 11.6)), 3.0, s, eframe::egui::StrokeKind::Middle);
            p.line_segment([c + vec2(-3.6, 7.4), c + vec2(3.6, 7.4)], s);
            p.add(Shape::line([(0.0, -4.4), (0.0, -1.0), (2.6, 0.6)].map(|(x, y)| c + vec2(x, y)).to_vec(), Stroke::new(1.4, ink)));
        }
        _ => {
            p.add(Shape::line(arc(c + vec2(0.0, 0.8), 6.4, -PI / 2.0 + 0.62, PI * 1.5 - 0.62), s));
            p.line_segment([c + vec2(0.0, -7.4), c + vec2(0.0, -0.4)], s);
        }
    }
}
/// `kind` : 0 précédent, 1 pause ou lecture, 2 suivant.
pub fn track(p: &Painter, c: Pos2, kind: usize, playing: bool, ink: Color32) {
    let block = |x: f32, y: f32, w: f32, h: f32| {
        p.rect_filled(Rect::from_min_size(c + vec2(x, y), vec2(w, h)), 0.8, ink);
    };
    let tri = |a: (f32, f32), b: (f32, f32), d: (f32, f32)| {
        p.add(Shape::convex_polygon(vec![c + vec2(a.0, a.1), c + vec2(b.0, b.1), c + vec2(d.0, d.1)], ink, Stroke::new(1.0, ink)));
    };
    match (kind, playing) {
        (0, _) => {
            block(-6.2, -5.4, 1.9, 10.8);
            tri((5.4, -4.6), (5.4, 4.6), (-2.2, 0.0));
        }
        (1, true) => {
            block(-5.0, -5.8, 3.5, 11.6);
            block(1.5, -5.8, 3.5, 11.6);
        }
        (1, false) => tri((-3.6, -5.4), (-3.6, 5.4), (5.4, 0.0)),
        _ => {
            block(4.3, -5.4, 1.9, 10.8);
            tri((-5.4, -4.6), (-5.4, 4.6), (2.2, 0.0));
        }
    }
}

/// Le ciel, dans ce carré.
pub fn sky(p: &Painter, r: Rect, sky: Sky, day: bool) {
    let u = r.width() / 48.0;
    let at = |x: f32, y: f32| r.min + vec2(x, y) * u;
    let warm = Color32::from_rgb(255, 233, 168);
    let snow = Color32::from_rgb(245, 248, 252);
    let sun = |x: f32, y: f32, k: f32| {
        if day {
            p.circle_filled(at(x, y), k * u, warm);
        } else {
            let (a, b) = moon(at(x, y), k * u, -PI / 4.0);
            let mut m = Mesh::default();
            a.iter().zip(&b).for_each(|(q, w)| {
                m.colored_vertex(*q, warm);
                m.colored_vertex(*w, warm);
            });
            (0..a.len() as u32 - 1).for_each(|i| {
                m.add_triangle(2 * i, 2 * i + 1, 2 * i + 2);
                m.add_triangle(2 * i + 1, 2 * i + 3, 2 * i + 2);
            });
            p.add(Shape::mesh(m));
            p.add(Shape::closed_line(a.into_iter().chain(b.into_iter().rev()).collect(), Stroke::new(0.8, warm)));
        }
    };
    let cloud = |y: f32, ink: Color32| {
        p.circle_filled(at(15.0, 22.0 + y), 9.0 * u, ink);
        p.circle_filled(at(26.0, 18.0 + y), 10.5 * u, ink);
        p.circle_filled(at(35.5, 24.0 + y), 7.5 * u, ink);
        p.rect_filled(Rect::from_min_max(at(9.0, 21.0 + y), at(41.0, 31.5 + y)), 5.2 * u, ink);
    };
    let line = |a: Pos2, b: Pos2, w: f32, ink: Color32| {
        p.line_segment([a, b], Stroke::new(w * u, ink));
    };
    match sky {
        Sky::Clear => {
            sun(24.0, 20.0, if day { 8.5 } else { 11.0 });
            if day {
                for i in 0..8 {
                    let (s, c) = (i as f32 * PI / 4.0).sin_cos();
                    line(at(24.0 + c * 12.5, 20.0 + s * 12.5), at(24.0 + c * 16.5, 20.0 + s * 16.5), 2.4, warm);
                }
            }
        }
        Sky::Few => {
            sun(32.0, 11.0, 8.5);
            cloud(3.0, snow);
        }
        Sky::Cloud => {
            p.circle_filled(at(35.0, 14.0), 8.0 * u, white(0.45));
            cloud(3.0, snow);
        }
        Sky::Fog => {
            cloud(-5.0, snow);
            for (i, w) in [(0, 30.0), (1, 24.0)] {
                line(at(24.0 - w / 2.0, 32.0 + 4.6 * i as f32), at(24.0 + w / 2.0, 32.0 + 4.6 * i as f32), 2.3, white(0.7));
            }
        }
        Sky::Rain => {
            cloud(-5.0, snow);
            for x in [16.0, 25.0, 34.0] {
                line(at(x + 1.5, 30.0), at(x - 1.5, 37.0), 2.5, Color32::from_rgb(150, 196, 255));
            }
        }
        Sky::Snow => {
            cloud(-5.0, snow);
            for (x, y) in [(16.0, 31.0), (25.0, 35.0), (34.0, 31.0)] {
                p.circle_filled(at(x, y), 2.1 * u, snow);
            }
        }
        Sky::Storm => {
            cloud(-5.0, Color32::from_rgb(214, 219, 228));
            p.add(Shape::convex_polygon(vec![at(27.0, 25.0), at(20.0, 33.0), at(24.5, 33.0)], warm, Stroke::NONE));
            p.add(Shape::convex_polygon(vec![at(24.0, 31.5), at(28.5, 31.5), at(21.5, 40.0)], warm, Stroke::NONE));
        }
    }
}

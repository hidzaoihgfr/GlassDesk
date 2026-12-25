//! Le flou du verre : ce qu'il y a derrière, déjà quatre fois plus petit, étalé en quelques passages.
use eframe::egui::{Color32, ColorImage};

/// De combien l'image est réduite avant d'être floutée.
pub const LESS: i32 = 4;

/// `pixels` : rouge, vert, bleu, et un quatrième sans importance.
pub fn blur(w: usize, h: usize, pixels: &[u8], reach: i32) -> ColorImage {
    let mut a: Vec<[f32; 3]> = pixels.chunks_exact(4).map(|p| [p[0] as f32, p[1] as f32, p[2] as f32]).collect();
    let mut b = a.clone();
    // Trois moyennes d'affilée, dans un sens puis dans l'autre, valent un vrai flou.
    for _ in 0..3 {
        pass(&a, &mut b, w, 1, h, w, reach);
        pass(&b, &mut a, h, w, w, 1, reach);
    }
    let soft = |c: &[f32; 3]| {
        // Des couleurs un peu plus vives : le flou les éteint toujours.
        let gray = c[0] * 0.30 + c[1] * 0.59 + c[2] * 0.11;
        // Une fenêtre blanche derrière ne doit pas éblouir : plus c'est clair, plus c'est assombri.
        let calm = 1.0 / (1.0 + 1.15 * gray / 255.0);
        let k = c.map(|v| ((gray + (v - gray) * 1.22) * calm).clamp(0.0, 255.0) as u8);
        Color32::from_rgb(k[0], k[1], k[2])
    };
    ColorImage::new([w, h], a.iter().map(soft).collect())
}

/// Une moyenne qui glisse le long de chaque ligne. `step` : d'un point au suivant ; `jump` : d'une ligne à l'autre.
fn pass(from: &[[f32; 3]], to: &mut [[f32; 3]], n: usize, step: usize, lines: usize, jump: usize, reach: i32) {
    let k = 1.0 / (2 * reach + 1) as f32;
    for l in 0..lines {
        let at = |i: i32| from[l * jump + i.clamp(0, n as i32 - 1) as usize * step];
        let mut s = [0f32; 3];
        for i in -reach..=reach {
            let p = at(i);
            (0..3).for_each(|c| s[c] += p[c]);
        }
        for i in 0..n as i32 {
            to[l * jump + i as usize * step] = s.map(|c| c * k);
            let (p, q) = (at(i + reach + 1), at(i - reach));
            (0..3).for_each(|c| s[c] += p[c] - q[c]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_without_losing_light() {
        // Un gris reste le même, et un trait blanc s'étale sans changer la lumière totale.
        let flat = blur(40, 30, &[90u8; 40 * 30 * 4], 4);
        assert!(flat.pixels().iter().all(|c| c.r().abs_diff(64) <= 1 && c.r() == c.b()), "{:?}", flat.pixels()[0]);
        let mut px = vec![0u8; 60 * 40 * 4];
        (0..40).for_each(|y| px[(y * 60 + 30) * 4..][..3].fill(255));
        let i = blur(60, 40, &px, 4);
        let row: Vec<u32> = (0..60).map(|x| i.pixels()[20 * 60 + x].r() as u32).collect();
        assert!(row[30] < 60 && row[24] > 3 && row[5] == 0, "{row:?}");
        assert!((190..=262).contains(&row.iter().sum::<u32>()), "{row:?}");
        // Même devant du blanc, un texte blanc reste lisible.
        assert!(blur(8, 8, &[255; 256], 4).pixels()[0].r() < 125);
    }
}

//! Le verre, pixel par pixel : ce que Windows a peint sur un fond gris devient une lumière posée sur du verre sombre.
//! Partout ici, quatre octets par pixel : bleu, vert, rouge et opacité, les couleurs déjà multipliées par l'opacité.

/// Le gris sombre de Windows, derrière les fichiers.
pub const GREY: u32 = 25;
/// La noirceur du verre, de 0 à 255.
pub const VEIL: u32 = 168;

/// Ce qui dépasse du gris de Windows : plus rien pour le fond, et le blanc reste tout à fait blanc.
const SHINE: [u8; 256] = {
    let mut t = [0; 256];
    let mut v = GREY as usize + 1;
    while v < 256 {
        t[v] = (((v as u32 - GREY) * 255 + (255 - GREY) / 2) / (255 - GREY)) as u8;
        v += 1;
    }
    t
};
/// Une opacité, posée sur la noirceur du verre.
const DEEP: [u8; 256] = {
    let mut t = [0; 256];
    let mut a = 0;
    while a < 256 {
        t[a] = (a as u32 + (255 - a as u32) * VEIL / 255) as u8;
        a += 1;
    }
    t
};

/// Un pixel de Windows, tel qu'il doit être posé sur le verre.
///
/// Windows peint sur du gris, et laisse l'opacité à zéro sous le fond comme sous les textes. Ce qui dépasse du gris est donc de la
/// lumière : un texte blanc reste blanc, ses bords se fondent dans le verre, et le gris disparaît. Ce qui est opaque le reste.
#[inline]
pub fn glass(p: u32) -> u32 {
    let [b, g, r, a] = p.to_le_bytes();
    match a {
        255 => p,
        0 => {
            let (b, g, r) = (SHINE[b as usize], SHINE[g as usize], SHINE[r as usize]);
            // Sous un texte, l'opacité est à retrouver : autant que ce qui brille.
            u32::from_le_bytes([b, g, r, DEEP[r.max(g).max(b) as usize]])
        }
        _ => {
            let back = ((255 - a as u32) * GREY / 255) as u8;
            let (b, g, r) = (b.saturating_sub(back), g.saturating_sub(back), r.saturating_sub(back));
            u32::from_le_bytes([b, g, r, DEEP[a as usize].max(r).max(g).max(b)])
        }
    }
}

/// Tout un dessin. `wide` : ses pixels par ligne, dont les `w` premiers comptent. `solid` : ce que Windows y dit opaque ne l'est pas.
pub fn glaze(all: &mut [u32], wide: usize, w: usize, h: usize, solid: bool) {
    // Presque tout est du fond : huit pixels pareils d'un coup, et le calcul ne se refait que quand la couleur change.
    let (mut last, mut out) = (0, glass(0));
    let keep = if solid { 0x00ff_ffff } else { u32::MAX };
    for line in all.chunks_mut(wide.max(1)).take(h) {
        let n = w.min(line.len());
        for eight in line[..n].chunks_mut(8) {
            if eight.iter().fold(0, |d, p| d | (*p & keep) ^ last) == 0 {
                eight.fill(out);
                continue;
            }
            for p in eight {
                let now = *p & keep;
                if now != last {
                    (last, out) = (now, glass(now));
                }
                *p = out;
            }
        }
    }
}

/// Comment une plaque se montre.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Tile {
    /// La souris est dessus.
    Hover,
    Chosen,
    /// Choisie, et la souris est dessus.
    Both,
    /// Choisie, mais on s'occupe d'autre chose.
    Idle,
    /// Seulement le liseré : là où en est le clavier.
    Edge,
}
impl Tile {
    /// La clarté du verre et la force du liseré.
    fn force(self) -> (f32, f32) {
        match self {
            Tile::Hover => (0.070, 0.75),
            Tile::Chosen => (0.150, 1.30),
            Tile::Both => (0.190, 1.55),
            Tile::Idle => (0.095, 0.80),
            Tile::Edge => (0.0, 0.90),
        }
    }
}

/// Une plaque de verre aux coins ronds, avec son liseré qui prend la lumière en haut à gauche, et la rend un peu en face.
pub fn tile(w: usize, h: usize, round: f32, line: f32, how: Tile) -> Vec<u32> {
    let (fill, edge) = how.force();
    let (fw, fh) = (w as f32, h as f32);
    let k = round.min(fw / 2.0).min(fh / 2.0).max(0.0);
    let mut all = vec![0u32; w * h];
    for (y, row) in all.chunks_mut(w.max(1)).enumerate() {
        for (x, p) in row.iter_mut().enumerate() {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            // Distance au bord arrondi, négative à l'intérieur, et la direction vers l'extérieur.
            let (qx, qy) = ((px - fw / 2.0).abs() - fw / 2.0 + k, (py - fh / 2.0).abs() - fh / 2.0 + k);
            let far = (qx.max(0.0).powi(2) + qy.max(0.0).powi(2)).sqrt();
            let d = far + qx.max(qy).min(0.0) - k;
            if d > 0.5 {
                continue;
            }
            let (sx, sy) = ((px - fw / 2.0).signum(), (py - fh / 2.0).signum());
            let (nx, ny) = if far > 0.0 { (sx * qx.max(0.0) / far, sy * qy.max(0.0) / far) } else if qx > qy { (sx, 0.0) } else { (0.0, sy) };
            let lit = nx * -0.55 + ny * -0.83;
            let across = px / fw;
            let glow = if lit > 0.0 { lit * lit * (0.50 - 0.34 * across) } else { lit * lit * 0.20 * across };
            let inside = (0.5 - d).clamp(0.0, 1.0);
            // Le trait suit le bord, juste à l'intérieur.
            let on_line = (1.0 - ((d + line / 2.0).abs() - line / 2.0 + 0.5).clamp(0.0, 1.0)) * inside;
            // Un peu plus clair en haut.
            let body = fill * (1.15 - 0.30 * py / fh) * inside;
            let a = (body + (0.07 + glow) * edge * on_line).clamp(0.0, 1.0);
            let v = (a * 255.0 + 0.5) as u32;
            *p = v << 24 | v << 16 | v << 8 | v;
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    fn over(p: u32, back: u32) -> u32 {
        let a = p >> 24;
        (p & 255) + (255 - a) * back / 255
    }

    #[test]
    fn grey_becomes_glass() {
        for v in [0x131313, 0x191919] {
            assert_eq!(glass(v), VEIL << 24, "{v:06x}");
        }
        // La barre du bas, un peu plus claire chez Windows, le reste à peine.
        let p = glass(0x1c1c1c);
        assert!((p & 255) <= 4 && p >> 24 >= VEIL);
    }

    #[test]
    fn white_text_stays_white_and_its_edges_melt() {
        assert_eq!(glass(0x00ffffff), 0xffffffff);
        for back in [0, 90, 255] {
            // Un bord de lettre, à moitié couvert, sur le gris de Windows.
            let half = (255 + GREY) / 2;
            let got = over(glass(half << 16 | half << 8 | half), back);
            let want = 255 / 2 + over(VEIL << 24, back) / 2;
            assert!(got.abs_diff(want) <= 2, "fond {back} : {got} au lieu de {want}");
        }
    }

    #[test]
    fn stays_well_formed() {
        for a in [0u32, 1, 40, 128, 254, 255] {
            for c in [0u32, 12, 25, 26, 100, 255] {
                let c = c.min(if a == 0 { 255 } else { a + (255 - a) * GREY / 255 });
                let p = glass(a << 24 | c << 16 | (c / 2) << 8 | c / 3);
                assert!([p >> 16 & 255, p >> 8 & 255, p & 255].iter().all(|v| *v <= p >> 24), "{a} {c} : {p:08x}");
            }
        }
    }

    #[test]
    fn pictures_keep_their_colors() {
        assert_eq!(glass(0xff336699), 0xff336699);
        // Une icône à moitié transparente, posée par Windows sur son gris : la même, posée sur le verre.
        let under = |c: u32| c / 2 + GREY / 2;
        let p = glass(128 << 24 | under(200) << 16 | under(100) << 8 | under(40));
        for (s, c) in [(16, 200), (8, 100), (0, 40)] {
            assert!((p >> s & 255).abs_diff(c / 2) <= 2, "{p:08x}");
        }
    }

    #[test]
    fn text_on_a_tile_matches_the_tile() {
        // La plaque posée par Windows sur son gris, puis la même sous un texte, où Windows efface l'opacité.
        let a = 38;
        let c = a + (255 - a) * GREY / 255;
        let (beside, under) = (glass(a << 24 | c * 0x010101), glass(c * 0x010101));
        for back in [0, 128, 255] {
            assert!(over(beside, back).abs_diff(over(under, back)) <= 4, "{beside:08x} {under:08x}");
        }
    }

    #[test]
    fn only_touches_its_part() {
        let mut v = vec![0x191919u32; 8 * 4];
        glaze(&mut v, 8, 5, 3, false);
        assert!(v.iter().enumerate().all(|(i, p)| (*p == VEIL << 24) == (i % 8 < 5 && i / 8 < 3)));
        // Un fond que Windows dit opaque, comme celui de sa barre de défilement.
        let mut v = vec![0xff191919u32; 4];
        glaze(&mut v, 4, 4, 1, true);
        assert!(v.iter().all(|p| *p == VEIL << 24));
    }

    #[test]
    fn tiles_are_round_and_lit_from_the_top_left() {
        let (w, h) = (200, 30);
        let t = tile(w, h, 7.0, 1.0, Tile::Chosen);
        let at = |x: usize, y: usize| t[y * w + x] >> 24;
        assert_eq!(at(0, 0), 0);
        assert!(at(w / 2, 0) > at(w / 2, h / 2) + 20, "{} {}", at(w / 2, 0), at(w / 2, h / 2));
        assert!(at(20, 0) > at(w - 20, 0) && at(w - 20, h - 1) > at(20, h - 1));
        assert!(tile(w, h, 7.0, 1.0, Tile::Edge)[15 * w + 100] == 0);
        // Minuscule ou vide, rien ne casse.
        assert_eq!(tile(0, 0, 7.0, 1.0, Tile::Hover).len(), 0);
        assert_eq!(tile(1, 3, 7.0, 1.0, Tile::Hover).len(), 3);
    }
}

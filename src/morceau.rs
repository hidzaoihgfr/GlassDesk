//! Un morceau de musique : ce que la barre en montre, et le programme qui le joue.
use image::imageops::{crop_imm, resize, FilterType};
use image::RgbaImage;

/// Côté de la pochette envoyée à la barre, en pixels. Le même que dans `barre/src/musique.rs`.
pub const SIDE: u32 = 96;
/// Au-delà, c'est une émission en direct plutôt qu'un morceau : sa durée ne veut rien dire.
const LONGEST: i64 = 24 * 3600 * 1000;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Song {
    /// Le lecteur, tel que Windows le nomme.
    pub player: String,
    pub title: String,
    pub artist: String,
    pub shown: bool,
    pub playing: bool,
    /// Précédent, pause, suivant, et avancer dans le morceau.
    pub can: [bool; 4],
    /// Où il en est, et sa durée, en millièmes de seconde. Durée nulle : inconnue.
    pub at: i64,
    pub long: i64,
}

impl Song {
    /// Tel que la barre le lit : une ligne par chose.
    pub fn text(&self) -> String {
        let line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(200).collect::<String>();
        let bits = [self.shown, self.playing, self.can[0], self.can[1], self.can[2], self.can[3]];
        let flags = bits.iter().enumerate().fold(0, |f, (i, b)| f | (*b as u32) << i);
        let long = if (0..LONGEST).contains(&self.long) { self.long } else { 0 };
        format!("{flags}\n{}\n{long}\n{}\n{}", self.at.max(0), line(&self.title), line(&self.artist))
    }

    /// Faut-il prévenir la barre ? Elle avance toute seule : `past` millièmes de seconde après `old`, seul un vrai saut compte.
    pub fn differs(&self, old: &Song, past: i64) -> bool {
        let expected = old.at + if old.playing { past } else { 0 };
        Song { at: 0, ..self.clone() } != Song { at: 0, ..old.clone() } || (self.long > 0 && (self.at - expected).abs() > 1200)
    }
}

/// Un volume qui glisse vers celui demandé, au lieu de sauter. De 0 à 1.
#[derive(Clone, Copy, Debug)]
pub struct Ramp {
    pub now: f32,
    pub to: f32,
}
impl Ramp {
    pub fn new(now: f32) -> Ramp {
        Ramp { now, to: now }
    }
    /// Un peu plus ou un peu moins fort, au pour cent près. Renvoie le volume visé, de 0 à 100.
    pub fn turn(&mut self, by: f32) -> usize {
        let v = ((self.to + by).clamp(0.0, 1.0) * 100.0).round();
        self.to = v / 100.0;
        v as usize
    }
    /// Un petit pas, toutes les quinze millièmes de seconde. `true` : arrivé.
    pub fn step(&mut self) -> bool {
        self.now += (self.to - self.now) * 0.3;
        if (self.to - self.now).abs() < 0.004 {
            self.now = self.to;
        }
        self.now == self.to
    }
}

/// Le programme qui va avec un lecteur, sans son « .exe » : pour retrouver sa fenêtre et son volume.
pub fn program(player: &str) -> String {
    let l = player.to_lowercase();
    let known = ["spotify", "msedge", "chrome", "firefox", "opera", "brave", "vivaldi", "vlc", "deezer", "tidal", "itunes", "applemusic", "musicbee", "foobar2000", "aimp", "winamp", "discord"];
    if let Some(k) = known.iter().find(|k| l.contains(*k)) {
        return k.to_string();
    }
    if l.contains("microsoftedge") {
        return "msedge".into();
    }
    // Firefox se présente sous un numéro.
    if l.len() == 16 && l.bytes().all(|b| b.is_ascii_hexdigit()) {
        return "firefox".into();
    }
    let end = l.rsplit(['\\', '/']).next().unwrap_or(&l);
    end.split('!').next().unwrap_or(end).trim_end_matches(".exe").to_string()
}

/// La pochette, carrée et à la bonne taille, dans l'ordre de couleurs de Windows.
pub fn cover(i: RgbaImage) -> Vec<u8> {
    let (w, h) = i.dimensions();
    if w == 0 || h == 0 {
        return vec![];
    }
    // Spotify entoure la sienne de vide, avec son nom en dessous : le vrai carré est entre les deux bords vides.
    let solid = |x: u32| (0..h / 2).any(|y| i.get_pixel(x, y).0[3] > 8);
    let from = (0..w).find(|x| solid(*x)).unwrap_or(0);
    let to = (from..w).rev().find(|x| solid(*x)).map_or(w, |x| x + 1);
    let side = (to - from).min(h);
    let top = if from > 0 { 0 } else { (h - side) / 2 };
    let square = crop_imm(&i, from + (to - from - side) / 2, top, side, side).to_image();
    let small = resize(&square, SIDE, SIDE, FilterType::Triangle);
    small.pixels().flat_map(|p| p.0).collect::<Vec<u8>>().chunks_exact(4).flat_map(|c| {
        let k = |v: u8| (v as u16 * c[3] as u16 / 255) as u8;
        [k(c[2]), k(c[1]), k(c[0]), c[3]]
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    fn song() -> Song {
        Song { player: "Spotify.exe".into(), title: "Nightcall".into(), artist: "Kavinsky".into(), shown: true, playing: true, can: [true, true, true, false], at: 107_000, long: 258_000 }
    }

    #[test]
    fn is_written_line_by_line() {
        assert_eq!(song().text(), "31\n107000\n258000\nNightcall\nKavinsky");
        // Un titre sur deux lignes ne décale pas le reste, et un direct n'a pas de durée.
        let s = Song { title: "Deux\r\nlignes".into(), long: LONGEST * 3, playing: false, ..song() };
        assert_eq!(s.text(), "29\n107000\n0\nDeux lignes\nKavinsky");
        assert_eq!(Song { title: "é".repeat(900), ..song() }.text().lines().nth(3).map(|l| l.chars().count()), Some(200));
    }

    #[test]
    fn only_a_real_jump_is_worth_telling() {
        let (a, at) = (song(), |ms| Song { at: ms, ..song() });
        assert!(!at(112_300).differs(&a, 5_000));
        assert!(at(140_000).differs(&a, 5_000));
        assert!(at(107_000).differs(&a, 5_000), "le morceau n'a pas avancé");
        assert!(Song { playing: false, ..at(112_000) }.differs(&a, 5_000));
        let still = Song { playing: false, ..song() };
        assert!(!still.differs(&still, 60_000));
        // Durée inconnue : rien à suivre.
        let live = Song { long: 0, ..song() };
        assert!(!Song { at: 0, ..live.clone() }.differs(&live, 5_000));
    }

    #[test]
    fn the_volume_slides() {
        let mut r = Ramp::new(0.53);
        assert_eq!((r.turn(0.05), r.turn(0.05), r.turn(-0.05)), (58, 63, 58));
        let mut seen = vec![r.now];
        while !r.step() {
            assert!(r.now > *seen.last().unwrap() && r.now < 0.58, "{seen:?}");
            seen.push(r.now);
        }
        // Une quinzaine de pas au plus, soit moins d'un quart de seconde.
        assert!((4..16).contains(&seen.len()) && r.now == 0.58, "{seen:?}");
        // Il s'arrête aux deux bouts, et repart de là.
        assert_eq!((r.turn(3.0), r.turn(-0.05), r.turn(-9.0), r.turn(0.05)), (100, 95, 0, 5));
    }

    #[test]
    fn finds_the_program() {
        for (id, p) in [
            ("Spotify.exe", "spotify"),
            ("SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", "spotify"),
            ("MSEdge", "msedge"),
            ("Microsoft.MicrosoftEdge.Stable_8wekyb3d8bbwe!App", "msedge"),
            ("Chrome", "chrome"),
            ("308046B0AF4A39CB", "firefox"),
            ("OperaSoftware.OperaGXWebBrowser.1712345678", "opera"),
            ("AppleInc.AppleMusicWin_nzyj5cx40ttqa!App", "applemusic"),
            ("C:\\Outils\\Lecteur.exe", "lecteur"),
            ("glassdesk.exe", "glassdesk"),
        ] {
            assert_eq!(program(id), p, "{id}");
        }
    }

    #[test]
    fn crops_the_cover() {
        // Celle de Spotify : 33 colonnes vides, le carré, et un bandeau vert en dessous.
        let i = RgbaImage::from_fn(300, 300, |x, y| match (x, y) {
            (33..267, 0..234) => Rgba([200, 20, 10, 255]),
            (33..267, _) => Rgba([0, 255, 0, 255]),
            _ => Rgba([0, 0, 0, 0]),
        });
        let c = cover(i);
        assert_eq!(c.len(), (SIDE * SIDE * 4) as usize);
        assert!(c.chunks_exact(4).all(|p| p == [10, 20, 200, 255]), "{:?}", &c[c.len() - 8..]);
        // Une vidéo, en largeur : son milieu.
        let i = RgbaImage::from_fn(320, 180, |x, _| if (70..250).contains(&x) { Rgba([1, 2, 3, 255]) } else { Rgba([255, 0, 0, 255]) });
        assert!(cover(i).chunks_exact(4).all(|p| p == [3, 2, 1, 255]));
        assert!(cover(RgbaImage::new(0, 0)).is_empty());
        assert_eq!(cover(RgbaImage::new(5, 5)).len(), (SIDE * SIDE * 4) as usize);
    }
}

//! Les fonds d'écran : les scènes livrées avec GlassDesk, et les fichiers ajoutés, choisis ou tout juste téléchargés.
use crate::config::{store, Choice, Mine};
use anyhow::{bail, Context, Result};
use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

/// Une scène dessinée par la carte graphique : elle ne se répète jamais et ne pèse rien.
#[derive(Debug)]
pub struct Scene {
    pub id: &'static str,
    pub name: &'static str,
    /// Son image fixe, pour la fenêtre.
    pub still: &'static [u8],
    #[cfg_attr(not(windows), allow(dead_code))]
    pub code: &'static [u8],
    /// Largeur de dessin la plus grande : les scènes douces n'ont pas besoin de plus.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub most: u32,
}
impl PartialEq for Scene {
    fn eq(&self, o: &Scene) -> bool {
        self.id == o.id
    }
}

macro_rules! scene {
    ($id:literal, $name:literal, $most:literal) => {
        Scene {
            id: $id,
            name: $name,
            still: include_bytes!(concat!("../scenes/", $id, ".jpg")),
            #[cfg(windows)]
            code: include_bytes!(concat!(env!("OUT_DIR"), "/", $id, ".fs")),
            #[cfg(not(windows))]
            code: &[],
            most: $most,
        }
    };
}
pub static SCENES: [Scene; 7] = [
    scene!("verre", "Verre liquide", 1920),
    scene!("soie", "Soie noire", 1920),
    scene!("route", "Route de nuit", 2560),
    scene!("pluie", "Pluie sur la vitre", 1920),
    scene!("aurore", "Aurore", 1920),
    scene!("etoiles", "Ciel étoilé", 2560),
    scene!("ondes", "Ondes", 3840),
];

/// Ce que le fond d'écran doit montrer.
#[derive(Clone, Debug, PartialEq)]
pub enum What {
    Scene(&'static Scene),
    File(PathBuf),
}

/// Quel fond sur quel écran.
#[derive(Clone, Debug, Default, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub struct Plan {
    /// Celui des écrans qui n'en ont pas un à eux.
    pub all: Option<What>,
    /// `false` : seulement sur l'écran principal.
    pub everywhere: bool,
    pub own: HashMap<String, Option<What>>,
}
#[cfg_attr(not(windows), allow(dead_code))]
impl Plan {
    pub fn on(&self, screen: &str, main: bool) -> Option<What> {
        self.own.get(screen).cloned().unwrap_or_else(|| self.all.clone().filter(|_| main || self.everywhere))
    }
}

fn folder() -> PathBuf {
    store().join("fonds")
}
fn small(key: &str) -> PathBuf {
    store().join("vignettes").join(format!("{key}.jpg"))
}

pub fn find(c: &Choice) -> Option<What> {
    match c {
        Choice::Scene(id) => SCENES.iter().find(|s| s.id == id).map(What::Scene),
        Choice::Mine(f) => Some(folder().join(f)).filter(|p| p.is_file()).map(What::File),
    }
}

/// Le genre d'image d'un fichier, d'après son contenu. `None` : c'est autre chose, sans doute une vidéo.
pub fn picture(file: &Path) -> Option<image::ImageFormat> {
    let mut b = [0u8; 32];
    let n = std::fs::File::open(file).ok()?.read(&mut b).ok()?;
    image::guess_format(&b[..n]).ok().filter(|k| k.reading_enabled())
}

/// Nom lisible, tiré du nom du fichier.
pub fn title(file: &Path) -> String {
    let s: String = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default().replace(['_', '-', '.'], " ");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut c = s.chars();
    let s: String = c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default();
    if s.chars().count() > 34 { s.chars().take(33).chain(['…']).collect() } else { s }
}

/// Ajoute un fichier : il est gardé par GlassDesk, donc l'original peut être déplacé ou supprimé.
pub fn add(file: &Path) -> Result<Mine> {
    add_with(file, still)
}
fn add_with(file: &Path, still: impl Fn(&Path) -> Result<image::RgbImage>) -> Result<Mine> {
    let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !file.is_file() {
        bail!("ce n'est pas un fichier");
    }
    // Son image d'abord : un fichier illisible est refusé tout de suite.
    let i = still(file)?;
    std::fs::create_dir_all(folder())?;
    let stem: String = file.file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default().chars().filter(|c| c.is_alphanumeric() || " -_".contains(*c)).take(60).collect();
    let stem = if stem.trim().is_empty() { "fond".to_string() } else { stem.trim().to_string() };
    let name = (1..).map(|n| if n == 1 { format!("{stem}.{ext}") } else { format!("{stem} {n}.{ext}") }).find(|n| !folder().join(n).exists()).context("nom")?;
    let to = folder().join(&name);
    // Sur le même disque, un second nom pour le même fichier : aucune place de plus.
    if std::fs::hard_link(file, &to).is_err() {
        std::fs::copy(file, &to).context("le fichier n'a pas pu être copié")?;
    }
    if let Err(e) = keep(&name, i) {
        crate::journal!("vignette : {e:#}");
    }
    Ok(Mine { file: name, name: title(file) })
}

/// Ce fichier est-il déjà dans GlassDesk ? Même taille et même début : c'est lui.
pub fn known(mine: &[Mine], file: &Path) -> Option<Mine> {
    let start = |p: &Path| -> Option<(u64, Vec<u8>)> {
        let mut f = std::fs::File::open(p).ok()?;
        let n = f.metadata().ok()?.len();
        let mut b = vec![0u8; 65_536.min(n as usize)];
        f.read_exact(&mut b).ok()?;
        Some((n, b))
    };
    let it = start(file)?;
    mine.iter().find(|m| start(&folder().join(&m.file)).as_ref() == Some(&it)).cloned()
}

/// Vidéos arrivées depuis peu dans les téléchargements, la dernière d'abord.
pub fn downloaded(folder: &Path) -> Vec<PathBuf> {
    let mut v: Vec<(SystemTime, PathBuf)> = std::fs::read_dir(folder)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|f| {
            let p = f.path();
            let ext = p.extension()?.to_string_lossy().to_lowercase();
            let m = f.metadata().ok()?;
            let at = m.modified().ok()?;
            let fresh = at.elapsed().map(|e| e < Duration::from_secs(45 * 86_400)).unwrap_or(true);
            (["mp4", "mov", "m4v", "webm", "mkv", "wmv", "gif"].contains(&ext.as_str()) && m.is_file() && m.len() > 0 && fresh).then_some((at, p))
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.into_iter().take(12).map(|(_, p)| p).collect()
}

/// Retire un fond ajouté : seulement la copie de GlassDesk, jamais l'original.
pub fn remove(m: &Mine) {
    // Le fond d'écran le lit peut-être encore.
    let (f, s) = (folder().join(&m.file), small(&m.file));
    std::thread::spawn(move || {
        for _ in 0..20 {
            if !f.exists() || std::fs::remove_file(&f).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
        let _ = std::fs::remove_file(s);
    });
}

fn keep(key: &str, i: image::RgbImage) -> Result<()> {
    let to = small(key);
    std::fs::create_dir_all(to.parent().context("dossier")?)?;
    let i = image::DynamicImage::from(i).resize_to_fill(640, 360, image::imageops::FilterType::Triangle).into_rgb8();
    let mut b = vec![];
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut b, 86).encode_image(&i)?;
    std::fs::write(to, b)?;
    Ok(())
}

/// Vignette d'un fond, pour la fenêtre.
pub fn thumbnail(c: &Choice) -> Option<Vec<u8>> {
    match c {
        Choice::Scene(id) => SCENES.iter().find(|s| s.id == id).map(|s| s.still.to_vec()),
        Choice::Mine(f) => std::fs::read(small(f)).ok(),
    }
}

#[cfg(windows)]
pub fn still(file: &Path) -> Result<image::RgbImage> {
    crate::win::images::preview(file)
}
#[cfg(not(windows))]
pub fn still(file: &Path) -> Result<image::RgbImage> {
    Ok(image::open(file)?.into_rgb8())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_readable() {
        assert_eq!(title(Path::new("/x/mclaren_750s-spider.4k.mp4")), "Mclaren 750s spider 4k");
        assert_eq!(title(Path::new("élan.mp4")), "Élan");
        assert!(title(Path::new(&format!("{}.mp4", "a".repeat(80)))).chars().count() == 34);
    }

    #[test]
    fn keeps_its_own_copy() {
        let d = std::env::temp_dir().join(format!("glassdesk-fonds-{}", std::process::id()));
        std::env::set_var("GLASSDESK_REGLAGES", &d);
        let src = d.join("d'été #1 100%.png");
        std::fs::create_dir_all(&d).unwrap();
        image::RgbImage::from_pixel(64, 36, image::Rgb([200, 30, 30])).save(&src).unwrap();
        let still = |f: &Path| Ok(image::open(f)?.into_rgb8());
        let (a, b) = (add_with(&src, still).unwrap(), add_with(&src, still).unwrap());
        assert!(a.file != b.file && a.name == "D'été #1 100%");
        // La même vidéo, ajoutée deux fois, est reconnue ; une autre ne l'est pas.
        assert_eq!(known(&[a.clone()], &src).as_ref(), Some(&a));
        let other = d.join("autre.mp4");
        std::fs::write(&other, vec![7u8; std::fs::metadata(&src).unwrap().len() as usize]).unwrap();
        assert_eq!(known(&[a.clone()], &other), None);
        assert_eq!(downloaded(&d), vec![other]);
        std::fs::remove_file(&src).unwrap();
        let c = Choice::Mine(a.file.clone());
        assert!(matches!(find(&c), Some(What::File(_))) && thumbnail(&c).is_some());
        assert_eq!(picture(&folder().join(&a.file)), Some(image::ImageFormat::Png));
        std::fs::write(d.join("faux.mp4"), b"rien").unwrap();
        assert!(add_with(&d.join("faux.mp4"), still).is_err() && add_with(&d, still).is_err());
        let _ = std::fs::remove_dir_all(d);
    }
}

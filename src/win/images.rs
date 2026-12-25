//! Ouvre les images et les GIF, à côté : le fil qui dessine ne doit jamais attendre un fichier.
use crate::fonds;
use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, sync_channel, Receiver};
use std::time::Duration;

pub struct Frame {
    pub pixels: Vec<u8>,
    pub lasts: Duration,
}
pub struct Loaded {
    pub size: (u32, u32),
    pub first: Frame,
    /// Les images suivantes d'un fichier animé.
    pub more: Option<Receiver<Frame>>,
}

/// Bleu et rouge changent de place : c'est l'ordre des écrans.
fn swap(mut p: Vec<u8>) -> Vec<u8> {
    p.chunks_exact_mut(4).for_each(|c| c.swap(0, 2));
    p
}

/// Ouvre une image, animée ou non, dans son propre fil.
pub fn load(file: PathBuf) -> Receiver<Result<Loaded>> {
    use image::{codecs, AnimationDecoder, ImageDecoder, ImageFormat};
    let (ok, got) = channel();
    std::thread::spawn(move || {
        let open = || -> Result<std::io::BufReader<std::fs::File>> { Ok(std::io::BufReader::new(std::fs::File::open(&file).context("l'image n'est plus là")?)) };
        // Un fichier animé se lit au fur et à mesure : entier, il remplirait la mémoire.
        let frames = |k: ImageFormat| -> Result<Option<image::Frames<'static>>> {
            Ok(match k {
                ImageFormat::Gif => Some(codecs::gif::GifDecoder::new(open()?)?.into_frames()),
                ImageFormat::WebP => {
                    let d = codecs::webp::WebPDecoder::new(open()?)?;
                    if d.has_animation() { Some(d.into_frames()) } else { None }
                }
                _ => None,
            })
        };
        let work = || -> Result<()> {
            let kind = fonds::picture(&file).context("ce fichier n'est pas une image")?;
            let Some(mut all) = frames(kind)? else {
                let mut r = image::ImageReader::new(open()?);
                r.set_format(kind);
                let mut d = r.into_decoder()?;
                // Une photo de téléphone peut être couchée.
                let turn = d.orientation().unwrap_or(image::metadata::Orientation::NoTransforms);
                let mut i = image::DynamicImage::from_decoder(d)?;
                i.apply_orientation(turn);
                if i.width() > 3840 || i.height() > 2400 {
                    i = i.resize(3840, 2400, image::imageops::FilterType::Triangle);
                }
                let size = (i.width(), i.height());
                let _ = ok.send(Ok(Loaded { size, first: Frame { pixels: swap(i.into_rgba8().into_raw()), lasts: Duration::MAX }, more: None }));
                return Ok(());
            };
            let read = |f: image::Frame| {
                let lasts = Duration::from(f.delay()).max(Duration::from_millis(20));
                let b = f.into_buffer();
                (b.dimensions(), Frame { pixels: swap(b.into_raw()), lasts })
            };
            let (size, first) = read(all.next().context("image vide")??);
            let (next, more) = sync_channel(2);
            let _ = ok.send(Ok(Loaded { size, first, more: Some(more) }));
            loop {
                for f in all {
                    if next.send(read(f?).1).is_err() {
                        return Ok(());
                    }
                }
                all = frames(kind)?.context("image vide")?;
            }
        };
        if let Err(e) = work() {
            let _ = ok.send(Err(e));
        }
    });
    got
}

/// Image d'un fichier pour la fenêtre de GlassDesk : celle du milieu d'une vidéo, ou l'image elle-même.
pub fn preview(file: &Path) -> Result<image::RgbImage> {
    let i = match fonds::picture(file) {
        Some(k) => {
            let mut r = image::ImageReader::open(file)?;
            r.set_format(k);
            r.decode().context("cette image est illisible")?.into_rgb8()
        }
        None => {
            let f = file.to_path_buf();
            std::thread::spawn(move || {
                super::init_thread()?;
                super::video::still(&f)
            })
            .join()
            .map_err(|_| anyhow::anyhow!("la vidéo n'a pas pu être ouverte"))??
        }
    };
    Ok(i)
}

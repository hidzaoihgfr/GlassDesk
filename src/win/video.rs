//! Les vidéos, lues par Windows lui-même : par la carte graphique quand elle le peut, sans le son, et en boucle.
use super::carte::{Gpu, Layer};
use super::wide;
use anyhow::{bail, Context, Result};
use parking_lot::Mutex;
use std::path::Path;
use std::sync::Arc;
use windows::core::{implement, Interface, BSTR, HRESULT, PCWSTR};
use windows::Win32::Foundation::{RECT, S_OK};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Media::MediaFoundation::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};

#[derive(Default)]
struct News {
    ready: bool,
    error: Option<String>,
}

#[implement(IMFMediaEngineNotify)]
struct Ear(Arc<Mutex<News>>);

impl IMFMediaEngineNotify_Impl for Ear_Impl {
    fn EventNotify(&self, event: u32, a: usize, b: u32) -> windows::core::Result<()> {
        let mut n = self.0.lock();
        match MF_MEDIA_ENGINE_EVENT(event as i32) {
            MF_MEDIA_ENGINE_EVENT_LOADEDDATA => n.ready = true,
            MF_MEDIA_ENGINE_EVENT_ERROR => {
                n.error = Some(match MF_MEDIA_ENGINE_ERR(a as i32) {
                    MF_MEDIA_ENGINE_ERR_SRC_NOT_SUPPORTED | MF_MEDIA_ENGINE_ERR_DECODE => "Windows ne sait pas lire cette vidéo. Essayez-la en MP4.".into(),
                    _ => format!("la vidéo n'a pas pu être lue ({:#010x})", b),
                })
            }
            _ => {}
        }
        Ok(())
    }
}

pub struct Player {
    engine: IMFMediaEngine,
    _manager: IMFDXGIDeviceManager,
    news: Arc<Mutex<News>>,
    /// L'image en cours, et la précédente : elle sert au fondu quand la vidéo recommence.
    now: Option<Layer>,
    before: Option<Layer>,
    last: i64,
}

pub enum Step {
    /// Rien de nouveau.
    Same,
    Frame,
    /// La vidéo vient de recommencer ; voici sa dernière image.
    Again(Layer),
}

impl Player {
    pub fn open(gpu: &Gpu, file: &Path) -> Result<Player> {
        unsafe {
            let mut token = 0;
            let mut m = None;
            MFCreateDXGIDeviceManager(&mut token, &mut m)?;
            let manager = m.context("carte graphique indisponible")?;
            manager.ResetDevice(&gpu.device, token)?;
            let news = Arc::new(Mutex::new(News::default()));
            let ear: IMFMediaEngineNotify = Ear(news.clone()).into();
            let mut a = None;
            MFCreateAttributes(&mut a, 3)?;
            let a = a.context("réglages absents")?;
            a.SetUnknown(&MF_MEDIA_ENGINE_CALLBACK, &ear)?;
            a.SetUnknown(&MF_MEDIA_ENGINE_DXGI_MANAGER, &manager)?;
            a.SetUINT32(&MF_MEDIA_ENGINE_VIDEO_OUTPUT_FORMAT, DXGI_FORMAT_B8G8R8A8_UNORM.0 as u32)?;
            let f: IMFMediaEngineClassFactory = CoCreateInstance(&CLSID_MFMediaEngineClassFactory, None, CLSCTX_INPROC_SERVER).context("le lecteur vidéo de Windows est absent")?;
            let engine = f.CreateInstance(MF_MEDIA_ENGINE_FORCEMUTE.0 as u32, &a)?;
            engine.SetMuted(true)?;
            engine.SetLoop(true)?;
            engine.SetAutoPlay(true)?;
            // Ouvert par nous : les noms avec des accents ou des signes particuliers passent sans souci.
            let path = wide(&file.to_string_lossy());
            let stream = MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE, PCWSTR(path.as_ptr())).context("la vidéo n'est plus là")?;
            engine.cast::<IMFMediaEngineEx>()?.SetSourceFromByteStream(&stream, &BSTR::from(file.to_string_lossy().as_ref()))?;
            Ok(Player { engine, _manager: manager, news, now: None, before: None, last: -1 })
        }
    }

    pub fn error(&self) -> Option<String> {
        self.news.lock().error.clone()
    }

    pub fn image(&self) -> Option<&Layer> {
        self.now.as_ref()
    }

    pub fn pause(&self, on: bool) {
        unsafe {
            let _ = if on { self.engine.Pause() } else { self.engine.Play() };
        }
    }

    pub fn position(&self) -> f64 {
        unsafe { self.engine.GetCurrentTime() }
    }
    pub fn seek(&self, at: f64) {
        unsafe {
            let _ = self.engine.SetCurrentTime(at);
        }
    }

    /// Prend l'image du moment, s'il y en a une nouvelle.
    pub fn step(&mut self, gpu: &Gpu) -> Result<Step> {
        if !self.news.lock().ready {
            return Ok(Step::Same);
        }
        let mut at = 0i64;
        let r: HRESULT = unsafe { (Interface::vtable(&self.engine).OnVideoStreamTick)(self.engine.as_raw(), &mut at) };
        if r != S_OK || at == self.last {
            return Ok(Step::Same);
        }
        let (mut w, mut h) = (0u32, 0u32);
        unsafe { self.engine.GetNativeVideoSize(Some(&mut w), Some(&mut h))? };
        if w == 0 || h == 0 {
            bail!("cette vidéo n'a pas d'image");
        }
        // Les deux images s'échangent leur place à chaque fois.
        std::mem::swap(&mut self.now, &mut self.before);
        if self.now.as_ref().map(|l| l.size) != Some((w, h)) {
            self.now = Some(gpu.layer(w, h, None)?);
        }
        let to = self.now.as_ref().context("image absente")?;
        unsafe { self.engine.TransferVideoFrame(&to.texture, None, &RECT { left: 0, top: 0, right: w as i32, bottom: h as i32 }, None)? };
        let again = self.last > 0 && at + 5_000_000 < self.last;
        self.last = at;
        // Sa texture est donnée : une autre sera créée à l'image suivante.
        Ok(match if again { self.before.take() } else { None } {
            Some(l) => Step::Again(l),
            None => Step::Frame,
        })
    }
}

impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}

/// Une image de la vidéo, pour la montrer dans la fenêtre. Rouge, vert, bleu.
pub fn still(file: &Path) -> Result<image::RgbImage> {
    let path = wide(&file.to_string_lossy());
    unsafe {
        let mut a = None;
        MFCreateAttributes(&mut a, 1)?;
        let a = a.context("réglages absents")?;
        a.SetUINT32(&MF_SOURCE_READER_ENABLE_VIDEO_PROCESSING, 1)?;
        let r = MFCreateSourceReaderFromURL(PCWSTR(path.as_ptr()), &a).context("Windows ne sait pas lire cette vidéo. Essayez-la en MP4.")?;
        let first = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false)?;
        r.SetStreamSelection(first, true).context("ce fichier ne contient pas de vidéo")?;
        let t = MFCreateMediaType()?;
        t.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
        t.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_RGB32)?;
        r.SetCurrentMediaType(first, None, &t).context("Windows ne sait pas lire cette vidéo. Essayez-la en MP4.")?;
        // Un peu après le début, souvent noir.
        let long = r.GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE.0 as u32, &MF_PD_DURATION).ok().and_then(|v| u64::try_from(&v).ok()).unwrap_or(0);
        let _ = r.SetCurrentPosition(&windows::core::GUID::zeroed(), &PROPVARIANT::from((long / 5).min(50_000_000) as i64));
        let t = r.GetCurrentMediaType(first)?;
        let size = t.GetUINT64(&MF_MT_FRAME_SIZE)?;
        let (w, h) = ((size >> 32) as usize, size as u32 as usize);
        let row = t.GetUINT32(&MF_MT_DEFAULT_STRIDE).map(|s| s as i32).unwrap_or(w as i32 * 4);
        for _ in 0..200 {
            let (mut flags, mut sample) = (0u32, None);
            r.ReadSample(first, 0, None, Some(&mut flags), None, Some(&mut sample))?;
            if let Some(s) = sample {
                let b = s.ConvertToContiguousBuffer()?;
                let (mut p, mut n) = (std::ptr::null_mut(), 0u32);
                b.Lock(&mut p, None, Some(&mut n))?;
                let bytes = std::slice::from_raw_parts(p, n as usize).to_vec();
                b.Unlock()?;
                let step = row.unsigned_abs() as usize;
                if w == 0 || h == 0 || bytes.len() < step * (h - 1) + w * 4 {
                    bail!("image de la vidéo illisible");
                }
                return Ok(image::RgbImage::from_fn(w as u32, h as u32, |x, y| {
                    // Un pas négatif : la première ligne est en bas.
                    let line = if row < 0 { h - 1 - y as usize } else { y as usize };
                    let i = line * step + x as usize * 4;
                    image::Rgb([bytes[i + 2], bytes[i + 1], bytes[i]])
                }));
            }
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                break;
            }
        }
        bail!("cette vidéo n'a pas d'image")
    }
}

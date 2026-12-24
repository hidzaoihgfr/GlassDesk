//! Ce que la fenêtre demande à Windows. Hors de Windows, de quoi montrer l'interface pendant le développement.
#[cfg(not(windows))]
pub use self::none::*;
#[cfg(windows)]
pub use self::real::*;

#[cfg(windows)]
mod real {
    use crate::app::{Shared, Status};
    use crate::fonds;
    use crate::win::{barre, depot, fond, veille, wide};
    use anyhow::Result;
    use parking_lot::Mutex;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::Arc;
    use windows::core::{w, PCWSTR};
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::*;
    use windows::Win32::System::SystemInformation::GetLocalTime;
    use windows::Win32::UI::WindowsAndMessaging::*;

    /// Le bureau : le fond d'écran et la barre des tâches.
    pub struct Desk {
        pub shared: Arc<Shared>,
        pub fond: fond::Engine,
        bar: Mutex<Option<barre::Keeper>>,
        held: AtomicBool,
    }

    impl Desk {
        pub fn start(shared: Arc<Shared>) -> Arc<Desk> {
            let d = Desk { fond: fond::Engine::start(), bar: Mutex::new(Some(barre::Keeper::start(shared.clone()))), held: AtomicBool::new(false), shared };
            d.everywhere();
            d.show();
            Arc::new(d)
        }
        /// Montre le fond choisi dans les réglages.
        pub fn show(&self) {
            let w = self.shared.config.lock().what();
            self.fond.order(fond::Order::Show(w));
        }
        pub fn everywhere(&self) {
            let on = self.shared.config.lock().everywhere;
            self.fond.order(fond::Order::Everywhere(on));
        }
        /// Applique l'aspect de la barre choisi dans les réglages.
        pub fn dress(&self) {
            if let Some(b) = &*self.bar.lock() {
                b.refresh();
            }
        }
        /// Rend le bureau à Windows, comme il était.
        pub fn close(&self) {
            drop(self.bar.lock().take());
            self.fond.close();
        }
        pub fn hold(&self, on: bool) {
            self.held.store(on, Ordering::Relaxed);
            self.fond.order(fond::Order::Hold(on));
        }
        pub fn held(&self) -> bool {
            self.held.load(Ordering::Relaxed)
        }
        pub fn status(&self) -> Status {
            self.fond.status.lock().clone()
        }

        /// Le fond du bureau en petit, s'il a changé depuis cette image.
        pub fn mirror(&self, seen: u64) -> Option<(u64, eframe::egui::ColorImage)> {
            let m = self.fond.mirror.image.lock();
            let (n, size, b) = m.as_ref().filter(|(n, ..)| *n != seen)?;
            Some((*n, eframe::egui::ColorImage::from_rgba_unmultiplied(*size, b)))
        }
    }

    pub fn starts() -> bool {
        depot::starts()
    }
    pub fn set_starts(on: bool) -> Result<()> {
        depot::set_starts(on)
    }
    pub fn rival() -> bool {
        veille::rival()
    }
    pub fn restart_explorer() {
        barre::restart_explorer()
    }
    pub fn screens() -> usize {
        unsafe { GetSystemMetrics(SM_CMONITORS) }.max(1) as usize
    }

    /// Forme de l'écran principal : largeur sur hauteur.
    pub fn shape() -> f32 {
        unsafe { GetSystemMetrics(SM_CXSCREEN).max(1) as f32 / GetSystemMetrics(SM_CYSCREEN).max(1) as f32 }
    }
    pub fn clock() -> String {
        let t = unsafe { GetLocalTime() };
        format!("{:02}:{:02}", t.wHour, t.wMinute)
    }

    /// Le fond d'écran de Windows, pour le montrer tant qu'aucun autre n'est choisi.
    pub fn paper() -> Receiver<eframe::egui::ColorImage> {
        let (ok, got) = channel();
        std::thread::spawn(move || {
            let mut b = [0u16; 520];
            unsafe {
                let _ = SystemParametersInfoW(SPI_GETDESKWALLPAPER, b.len() as u32, Some(b.as_mut_ptr() as *mut _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
            }
            let file = PathBuf::from(crate::win::text(&b));
            let Some(kind) = fonds::picture(&file) else { return };
            let Ok(mut r) = image::ImageReader::open(&file) else { return };
            r.set_format(kind);
            if let Ok(i) = r.decode() {
                let i = i.thumbnail(960, 960).into_rgba8();
                let _ = ok.send(eframe::egui::ColorImage::from_rgba_unmultiplied([i.width() as usize, i.height() as usize], &i));
                crate::ui::wake();
            }
        });
        got
    }

    /// Le dossier des téléchargements, là où il est vraiment.
    pub fn downloads() -> Option<PathBuf> {
        unsafe {
            let p = SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None).ok()?;
            let s = p.to_string().ok();
            CoTaskMemFree(Some(p.0 as *const _));
            s.map(PathBuf::from)
        }
    }

    /// Ouvre une page dans le navigateur.
    pub fn open(url: &str) {
        let u = wide(url);
        unsafe {
            ShellExecuteW(None, w!("open"), PCWSTR(u.as_ptr()), None, None, SW_SHOWNORMAL);
        }
    }

    /// Demande des fichiers, avec la fenêtre habituelle de Windows.
    pub fn pick() -> Receiver<Vec<PathBuf>> {
        let (ok, got) = channel();
        std::thread::spawn(move || {
            let ask = || -> Result<Vec<PathBuf>> {
                unsafe {
                    let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
                    let d: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
                    d.SetTitle(w!("Choisir une vidéo ou une image"))?;
                    d.SetFileTypes(&[
                        COMDLG_FILTERSPEC { pszName: w!("Vidéos et images"), pszSpec: w!("*.mp4;*.m4v;*.mov;*.webm;*.mkv;*.wmv;*.avi;*.gif;*.webp;*.jpg;*.jpeg;*.png;*.bmp") },
                        COMDLG_FILTERSPEC { pszName: w!("Tous les fichiers"), pszSpec: w!("*.*") },
                    ])?;
                    d.SetOptions(d.GetOptions()? | FOS_ALLOWMULTISELECT | FOS_FILEMUSTEXIST | FOS_FORCEFILESYSTEM)?;
                    // Refermée sans rien choisir : ce n'est pas une erreur.
                    if d.Show(None).is_err() {
                        return Ok(vec![]);
                    }
                    let all = d.GetResults()?;
                    let mut v = vec![];
                    for i in 0..all.GetCount()? {
                        let p = all.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
                        v.push(PathBuf::from(p.to_string()?));
                        CoTaskMemFree(Some(p.0 as *const _));
                    }
                    Ok(v)
                }
            };
            let _ = ok.send(ask().unwrap_or_else(|e| {
                crate::journal!("choix d'un fichier : {e:#}");
                vec![]
            }));
            crate::ui::wake();
        });
        got
    }
}

#[cfg(not(windows))]
mod none {
    use crate::app::{Bar, Shared, Status};
    use anyhow::Result;
    use std::path::PathBuf;
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::Arc;

    pub struct Desk {
        pub shared: Arc<Shared>,
    }
    impl Desk {
        pub fn start(shared: Arc<Shared>) -> Arc<Desk> {
            *shared.bar.lock() = if std::env::var_os("GLASSDESK_SOUCI").is_some() { Bar::Failed("l'explorateur a refusé".into()) } else { Bar::Dressed };
            Arc::new(Desk { shared })
        }
        pub fn show(&self) {}
        pub fn everywhere(&self) {}
        pub fn dress(&self) {}
        pub fn status(&self) -> Status {
            if self.shared.config.lock().choice.is_none() { Status::Off } else { Status::Playing }
        }
        pub fn mirror(&self, _: u64) -> Option<(u64, eframe::egui::ColorImage)> {
            None
        }
    }
    pub fn starts() -> bool {
        true
    }
    pub fn set_starts(_: bool) -> Result<()> {
        Ok(())
    }
    pub fn rival() -> bool {
        std::env::var_os("GLASSDESK_RIVAL").is_some()
    }
    pub fn restart_explorer() {}
    pub fn screens() -> usize {
        2
    }
    pub fn shape() -> f32 {
        16.0 / 9.0
    }
    pub fn clock() -> String {
        "12:45".into()
    }
    /// Un fond d'essai, à la place de celui de Windows.
    pub fn paper() -> Receiver<eframe::egui::ColorImage> {
        let (ok, got) = channel();
        let i = eframe::egui::ColorImage::from_rgba_unmultiplied([64, 36], &(0..64 * 36).flat_map(|i| [(i % 64) as u8 * 2, 90 + (i / 64) as u8 * 2, 190, 255]).collect::<Vec<u8>>());
        let _ = ok.send(i);
        got
    }
    pub fn open(_: &str) {}
    pub fn downloads() -> Option<PathBuf> {
        std::env::var_os("GLASSDESK_RECUS").map(PathBuf::from)
    }
    pub fn pick() -> Receiver<Vec<PathBuf>> {
        channel().1
    }
}

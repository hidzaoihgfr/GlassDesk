//! Ce que la fenêtre demande à Windows. Hors de Windows, de quoi montrer l'interface pendant le développement.
#[cfg(not(windows))]
pub use self::none::*;
#[cfg(windows)]
pub use self::real::*;

#[cfg(windows)]
mod real {
    use crate::app::{sum, Shared, Shown, Status};
    use crate::fonds;
    use crate::win::{barre, bascule, clavier, depot, dossiers, economiseur, ecrans, fond, menu, musique, panneaux, partout, veille, wide};
    use anyhow::Result;
    use parking_lot::Mutex;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::mpsc::{channel, Receiver};
    use std::sync::Arc;
    use windows::core::{w, PCWSTR};
    use windows::Win32::Foundation::RECT;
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
        music: Mutex<Option<musique::Player>>,
        start: Mutex<Option<menu::StartMenu>>,
        tab: Mutex<Option<bascule::Switcher>>,
        panels: Mutex<Vec<panneaux::Keeper>>,
        folders: Mutex<Option<dossiers::Keeper>>,
        held: AtomicBool,
    }

    impl Desk {
        pub fn start(shared: Arc<Shared>) -> Arc<Desk> {
            let d = Desk { fond: fond::Engine::start(), bar: Mutex::new(Some(barre::Keeper::start(shared.clone()))), music: Mutex::new(Some(musique::Player::start(shared.clone()))), start: Mutex::new(None), tab: Mutex::new(None), panels: Mutex::new([&panneaux::TOASTS, &panneaux::QUICK].map(|h| panneaux::Keeper::start(shared.clone(), h)).into()), folders: Mutex::new(Some(dossiers::Keeper::start(shared.clone()))), held: AtomicBool::new(false), shared };
            d.show();
            d.serve();
            economiseur::watch(d.shared.clone());
            Arc::new(d)
        }
        /// Montre les fonds choisis dans les réglages.
        pub fn show(&self) {
            let p = self.shared.config.lock().plan();
            self.fond.order(fond::Order::Show(p));
        }
        /// Met le menu Démarrer et Alt + Tab en place, ou rend ceux de Windows.
        fn serve(&self) {
            let (on, over, tab) = {
                let c = self.shared.config.lock();
                (c.menu, c.over, c.tab)
            };
            clavier::OVER.store(over, Ordering::Relaxed);
            let mut s = self.start.lock();
            if on != s.is_some() {
                *s = on.then(|| menu::StartMenu::start(self.shared.clone()));
            }
            let mut t = self.tab.lock();
            if tab != t.is_some() {
                *t = tab.then(bascule::Switcher::start);
            }
        }
        /// Applique l'aspect de la barre choisi dans les réglages.
        pub fn dress(&self) {
            self.serve();
            partout::refresh();
            if let Some(b) = &*self.bar.lock() {
                b.refresh();
            }
            if let Some(m) = &*self.music.lock() {
                m.refresh();
            }
            self.panels.lock().iter().for_each(|p| p.refresh());
            if let Some(f) = &*self.folders.lock() {
                f.refresh();
            }
        }
        /// Rend le bureau à Windows, comme il était.
        pub fn close(&self) {
            economiseur::stop();
            drop(self.start.lock().take());
            drop(self.tab.lock().take());
            self.panels.lock().clear();
            drop(self.folders.lock().take());
            drop(self.music.lock().take());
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
        /// Où en est un écran.
        pub fn status(&self, screen: &str) -> Status {
            self.fond.board.status.lock().get(screen).cloned().unwrap_or_default()
        }
        /// Où en est l'ensemble.
        pub fn overall(&self) -> Status {
            sum(self.fond.board.status.lock().values().cloned())
        }

        /// Le fond d'un écran en petit, s'il a changé depuis cette image.
        pub fn mirror(&self, screen: &str, seen: u64) -> Option<(u64, eframe::egui::ColorImage)> {
            let all = self.fond.board.images.lock();
            let (n, size, b) = all.get(screen).filter(|(n, ..)| *n != seen)?;
            Some((*n, eframe::egui::ColorImage::from_rgba_unmultiplied(*size, b)))
        }
    }

    /// Les écrans branchés, et ceux où Windows montre une barre des tâches.
    pub fn screens() -> Vec<Shown> {
        let mut bars = vec![];
        unsafe {
            let mut last = None;
            while let Ok(h) = FindWindowExW(None, last, w!("Shell_SecondaryTrayWnd"), None) {
                if h.is_invalid() || bars.len() > 8 {
                    break;
                }
                let mut r = RECT::default();
                let _ = GetWindowRect(h, &mut r);
                bars.push(((r.left + r.right) / 2, (r.top + r.bottom) / 2));
                last = Some(h);
            }
        }
        ecrans::all()
            .into_iter()
            .map(|e| Shown {
                bar: e.main || bars.iter().any(|(x, y)| (e.all.left..e.all.right).contains(x) && (e.all.top..e.all.bottom).contains(y)),
                at: [e.all.left, e.all.top, e.all.right - e.all.left, e.all.bottom - e.all.top].map(|v| v as f32),
                key: e.key,
                name: e.name,
                main: e.main,
                echo: e.echo,
            })
            .collect()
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
    use crate::app::{Bar, Shared, Shown, Status};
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
        pub fn dress(&self) {}
        pub fn hold(&self, _: bool) {}
        pub fn status(&self, screen: &str) -> Status {
            if self.shared.config.lock().on(screen, true).is_none() { Status::Off } else { Status::Playing }
        }
        pub fn mirror(&self, _: &str, _: u64) -> Option<(u64, eframe::egui::ColorImage)> {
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
    pub fn screens() -> Vec<Shown> {
        let one = |key: &str, name: &str, main, at| Shown { key: key.into(), name: name.into(), main, echo: !main, at, bar: true };
        let mut v = vec![one("1", "Écran principal", true, [0.0, 0.0, 1920.0, 1080.0])];
        if std::env::var_os("GLASSDESK_ECRANS").is_some() {
            v.push(one("echo", "Écran d'Écho", false, [1920.0, 0.0, 1920.0, 1080.0]));
        }
        v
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

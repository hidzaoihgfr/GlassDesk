//! Tout ce qui est propre à Windows : la barre des tâches, le bureau, l'installation, l'icône près de l'horloge.
pub mod alttab;
pub mod applis;
pub mod arret;
pub mod barre;
pub mod bascule;
pub mod bureau;
pub mod carte;
pub mod clavier;
pub mod depot;
pub mod derriere;
pub mod dessus;
pub mod dossiers;
pub mod economiseur;
pub mod ecrans;
pub mod fenetres;
pub mod fond;
pub mod images;
pub mod menu;
pub mod musique;
pub mod ouvertes;
pub mod panneaux;
pub mod partout;
pub mod peintre;
pub mod reseau;
pub mod touche;
pub mod veille;
pub mod video;
pub mod zone;

use windows::Win32::Media::MediaFoundation::{MFStartup, MFSTARTUP_FULL, MF_VERSION};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};

/// Texte pour Windows : UTF-16 terminé par un zéro.
pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// Lit un texte de Windows, arrêté au premier zéro.
pub fn text(b: &[u16]) -> String {
    String::from_utf16_lossy(&b[..b.iter().position(|c| *c == 0).unwrap_or(b.len())])
}

/// Au lancement : tailles d'écran réelles, sans la mise à l'échelle de Windows.
pub fn init_process() {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
}

/// À appeler au début de chaque fil qui lit des vidéos.
pub fn init_thread() -> anyhow::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        MFStartup(MF_VERSION, MFSTARTUP_FULL)?;
    }
    Ok(())
}

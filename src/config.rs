//! Les réglages, gardés sur ce PC.
use crate::fonds::{self, What};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Aspect de la barre des tâches.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Default)]
pub enum Look {
    /// Celle de Windows.
    Plain,
    #[default]
    Clear,
    Glass,
}

/// Le fond choisi.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Choice {
    Scene(String),
    /// Fichier ajouté à la main, dans le dossier des fonds.
    Mine(String),
}

/// Un fond ajouté à la main.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Mine {
    pub file: String,
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
#[serde(default)]
pub struct Config {
    pub look: Look,
    /// Voile sombre derrière la barre, de 0 à 100.
    pub veil: u8,
    pub choice: Option<Choice>,
    pub mine: Vec<Mine>,
    pub everywhere: bool,
    /// On a déjà dit que GlassDesk reste près de l'horloge.
    pub told: bool,
    /// Dernière version dont les nouveautés ont été lues.
    pub news: String,
    /// Version téléchargée, avec son empreinte, prête à être mise en place.
    pub waiting: Option<(String, String)>,
    pub updated: String,
    pub failed: (String, u8),
    #[serde(skip)]
    path: PathBuf,
}

impl Default for Config {
    fn default() -> Self {
        Config { look: Look::Clear, veil: 0, choice: None, mine: vec![], everywhere: true, told: false, news: String::new(), waiting: None, updated: String::new(), failed: Default::default(), path: PathBuf::new() }
    }
}

fn base(var: &str) -> PathBuf {
    // Essais : des réglages à part.
    #[cfg(any(test, feature = "essai", not(windows)))]
    if let Some(d) = std::env::var_os("GLASSDESK_REGLAGES") {
        return d.into();
    }
    std::env::var_os(var).or_else(|| std::env::var_os("HOME")).map(PathBuf::from).unwrap_or_default().join("GlassDesk")
}
/// Réglages et journal.
pub fn folder() -> PathBuf {
    base("APPDATA")
}
/// Fonds d'écran et leurs vignettes : ils peuvent peser lourd, et n'ont pas à suivre le compte d'un PC à l'autre.
pub fn store() -> PathBuf {
    base("LOCALAPPDATA")
}

/// Au démarrage de Windows, un antivirus peut tenir le fichier un instant : le croire absent ferait tout oublier.
fn read(path: &Path) -> Option<Vec<u8>> {
    for _ in 0..30 {
        match std::fs::read(path) {
            Ok(b) => return Some(b),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return None,
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
    None
}

impl Config {
    pub fn load() -> Config {
        Self::from(folder().join("reglages.json"))
    }

    pub fn from(path: PathBuf) -> Config {
        let old = read(&path);
        let mut c: Config = old.as_deref().and_then(|b| serde_json::from_slice(b).ok()).unwrap_or_default();
        c.path = path;
        if old.is_none() {
            // Première ouverture : rien n'est nouveau pour quelqu'un qui découvre GlassDesk.
            c.news = env!("CARGO_PKG_VERSION").into();
            c.save();
        }
        c
    }

    pub fn save(&self) {
        let Some(d) = self.path.parent().filter(|d| !d.as_os_str().is_empty()) else { return };
        let _ = std::fs::create_dir_all(d);
        // Écrit à côté puis remplace : une coupure de courant ne laisse pas un fichier à moitié écrit.
        let tmp = self.path.with_extension("tmp");
        if serde_json::to_vec_pretty(self).ok().and_then(|b| std::fs::write(&tmp, b).ok()).is_some() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }

    /// Le fond choisi, s'il est toujours là.
    pub fn what(&self) -> Option<What> {
        self.choice.as_ref().and_then(fonds::find)
    }

    /// Voile de la barre, pour Windows : de 0 à 255.
    pub fn shade(&self) -> u8 {
        (self.veil.min(100) as u32 * 255 / 100) as u8
    }

    /// Cette version mérite-t-elle un essai ? Jamais une fois en place, et trois échecs au plus.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn wants(&self, version: &str) -> bool {
        self.updated != version && !(self.failed.0 == version && self.failed.1 >= 3)
    }

    /// Résultat d'une mise en place.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn tried(&mut self, version: String, ok: bool) {
        if ok {
            self.updated = version;
        } else if self.failed.0 == version {
            self.failed.1 += 1;
        } else {
            self.failed = (version, 1);
        }
        self.save();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_settings() {
        let p = std::env::temp_dir().join(format!("glassdesk-reglages-{}", std::process::id())).join("reglages.json");
        let mut c = Config::from(p.clone());
        assert_eq!((c.look, c.everywhere, c.choice.clone()), (Look::Clear, true, None));
        c.choice = Some(Choice::Scene("soie".into()));
        c.look = Look::Glass;
        c.save();
        let c = Config::from(p.clone());
        assert_eq!((c.look, c.choice), (Look::Glass, Some(Choice::Scene("soie".into()))));
        // Un fichier abîmé, ou écrit par une autre version, ne bloque rien.
        std::fs::write(&p, b"{").unwrap();
        assert_eq!(Config::from(p.clone()).look, Look::Clear);
        std::fs::write(&p, br#"{"look":"Glass","inconnu":3}"#).unwrap();
        assert_eq!(Config::from(p.clone()).look, Look::Glass);
        let _ = std::fs::remove_dir_all(p.parent().unwrap());
    }

    #[test]
    fn gives_up_on_a_broken_update() {
        let mut c = Config::default();
        (0..3).for_each(|_| c.tried("0.2.0".into(), false));
        assert!(!c.wants("0.2.0") && c.wants("0.2.1"));
        c.tried("0.2.1".into(), true);
        assert!(!c.wants("0.2.1"));
    }
}

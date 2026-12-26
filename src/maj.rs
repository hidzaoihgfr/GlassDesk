//! Mises à jour : un petit fichier en ligne annonce la dernière version de GlassDesk. Elle est téléchargée, vérifiée,
//! puis mise en place quand la fenêtre est fermée. Rien n'est envoyé : ni nom, ni adresse, ni réglage.
use anyhow::{bail, Context, Result};
use parking_lot::Mutex;
use serde::Deserialize;
use sha2::{Digest, Sha256};

const FEED: &str = "https://github.com/hidzaoihgfr/GlassDesk/releases/latest/download/version.json";
const PAGE: &str = "https://github.com/hidzaoihgfr/GlassDesk/releases/download/";

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct Latest {
    pub version: String,
    url: String,
    sha256: String,
}

/// Version téléchargée et vérifiée, prête à être mise en place.
static READY: Mutex<Option<String>> = Mutex::new(None);
pub fn ready() -> Option<String> {
    READY.lock().clone()
}

/// Nouveautés jusqu'à cette version, écrites dans NOUVEAUTES.md, la plus récente d'abord. `seen` : la dernière déjà lue. Une mise à
/// jour en saute parfois : trois au plus, une par ligne.
pub fn news(seen: &str, version: &str) -> Vec<(&'static str, Vec<&'static str>)> {
    let one = |p: &'static str| Some((p.split_once(" | ")?.0, p.lines().filter_map(|l| l.strip_prefix("- ")).collect()));
    include_str!("../NOUVEAUTES.md").split("\n## ").filter_map(one).filter(|(v, _)| newer(v, seen) && !newer(v, version)).take(3).collect()
}

/// « 1.10.0 » est plus récente que « 1.9.2 ».
pub fn newer(a: &str, b: &str) -> bool {
    let n = |s: &str| s.split('.').map(|x| x.trim().parse::<u32>().unwrap_or(0)).chain([0, 0, 0]).take(3).collect::<Vec<_>>();
    n(a) > n(b)
}

/// Lit l'annonce. `None` : rien de plus récent.
fn read(feed: &[u8], mine: &str) -> Result<Option<Latest>> {
    let l: Latest = serde_json::from_slice(feed).context("annonce illisible")?;
    if !newer(&l.version, mine) {
        return Ok(None);
    }
    // Seulement depuis la page de GlassDesk : une annonce trafiquée ne peut pas envoyer ailleurs.
    if !l.url.starts_with(PAGE) || l.sha256.len() != 64 {
        bail!("annonce inattendue : {}", l.url);
    }
    Ok(Some(l))
}

fn check(data: &[u8], l: &Latest) -> Result<()> {
    if hex::encode(Sha256::digest(data)) != l.sha256.to_lowercase() {
        bail!("le fichier reçu n'est pas celui annoncé");
    }
    if !data.starts_with(b"MZ") {
        bail!("le fichier reçu n'est pas un programme");
    }
    Ok(())
}

#[cfg(windows)]
pub use self::real::*;

#[cfg(windows)]
mod real {
    use super::*;
    use crate::app::Shared;
    use crate::config::Config;
    use crate::win::depot;
    use crate::Order;
    use std::path::PathBuf;
    use std::sync::mpsc::Sender;
    use std::sync::Arc;
    use std::time::Duration;

    const FIRST: Duration = Duration::from_secs(20);
    const EVERY: Duration = Duration::from_secs(3 * 3600);
    /// GlassDesk pèse une vingtaine de mégaoctets.
    const MOST: usize = 80 << 20;

    fn get(url: &str) -> Result<Vec<u8>> {
        crate::win::reseau::get(url, MOST)
    }

    fn waiting() -> Result<PathBuf> {
        Ok(depot::home()?.join("GlassDesk.nouveau.exe"))
    }

    /// Essais : l'annonce et le programme viennent d'un dossier.
    #[cfg(feature = "essai")]
    fn fetch(url: &str) -> Result<Vec<u8>> {
        match std::env::var_os("GLASSDESK_ANNONCE") {
            Some(d) => Ok(std::fs::read(PathBuf::from(d).join(url.rsplit('/').next().unwrap_or("")))?),
            None => get(url),
        }
    }
    #[cfg(not(feature = "essai"))]
    use self::get as fetch;

    /// Cherche une version plus récente, la télécharge et la vérifie.
    fn look(shared: &Shared) -> Result<Option<String>> {
        let Some(l) = read(&fetch(FEED)?, depot::version())? else { return Ok(None) };
        if READY.lock().as_ref() == Some(&l.version) || !shared.config.lock().wants(&l.version) {
            return Ok(None);
        }
        let data = fetch(&l.url)?;
        check(&data, &l)?;
        depot::write(&waiting()?, &data)?;
        {
            let mut c = shared.config.lock();
            c.waiting = Some((l.version.clone(), l.sha256.to_lowercase()));
            c.save();
        }
        *READY.lock() = Some(l.version.clone());
        Ok(Some(l.version))
    }

    /// Surveille les nouvelles versions, et prévient quand le moment est bon : la fenêtre est fermée.
    pub fn start(shared: Arc<Shared>, tell: Sender<Order>) {
        if !depot::is_home() {
            return;
        }
        std::thread::spawn(move || {
            std::thread::sleep(FIRST);
            let mut told = false;
            loop {
                match look(&shared) {
                    Ok(Some(v)) => crate::journal!("version {v} téléchargée et vérifiée"),
                    Ok(None) => {}
                    // Une fois suffit : hors ligne, le journal se remplirait.
                    Err(e) if !std::mem::replace(&mut told, true) => crate::journal!("mises à jour : {e:#}"),
                    Err(_) => {}
                }
                let mut left = EVERY;
                while !left.is_zero() {
                    std::thread::sleep(Duration::from_secs(20));
                    left = left.saturating_sub(Duration::from_secs(20));
                    if ready().is_some() && !crate::ui::is_open() {
                        let _ = tell.send(Order::Update);
                        break;
                    }
                }
            }
        });
    }

    /// Met en place la version qui attend, s'il y en a une. Fait quand la fenêtre est fermée, en quittant, et au lancement.
    pub fn place(c: &mut Config) -> Result<bool> {
        if !depot::is_home() {
            return Ok(false);
        }
        let Some((v, sum)) = c.waiting.take() else { return Ok(false) };
        let r = swap(&v, &sum).with_context(|| format!("version {v}"));
        c.tried(v, r.is_ok());
        r.map(|_| true)
    }

    /// Renomme un fichier, même si l'antivirus le tient un court instant.
    fn rename(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
        let mut r = std::fs::rename(from, to);
        for _ in 0..40 {
            if r.is_ok() || !from.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
            r = std::fs::rename(from, to);
        }
        r
    }

    /// Windows permet de renommer un programme ouvert, pas de l'écraser.
    fn swap(version: &str, sum: &str) -> Result<()> {
        let (exe, new, old) = (depot::exe()?, waiting()?, depot::home()?.join("GlassDesk.ancien.exe"));
        if !newer(version, depot::version()) {
            bail!("celle-ci est aussi récente");
        }
        if hex::encode(Sha256::digest(std::fs::read(&new).context("elle n'est plus là")?)) != sum {
            bail!("son fichier a changé depuis sa vérification");
        }
        let _ = std::fs::remove_file(&old);
        rename(&exe, &old).context("l'ancienne version n'a pas pu être mise de côté")?;
        if let Err(e) = rename(&new, &exe) {
            let _ = rename(&old, &exe);
            return Err(e).context("la nouvelle version n'a pas pu être mise en place");
        }
        Ok(())
    }

    /// Au lancement : efface ce que la mise à jour a laissé.
    pub fn tidy() {
        let (Ok(new), Ok(h)) = (waiting(), depot::home()) else { return };
        let _ = std::fs::remove_file(new);
        let old = h.join("GlassDesk.ancien.exe");
        // L'ancien programme finit peut-être de se fermer.
        std::thread::spawn(move || {
            for _ in 0..30 {
                if !old.exists() || std::fs::remove_file(&old).is_ok() {
                    return;
                }
                std::thread::sleep(Duration::from_secs(1));
            }
        });
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn waits_for_a_busy_file() {
            use std::os::windows::fs::OpenOptionsExt;
            let d = std::env::temp_dir().join(format!("glassdesk-renommer-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            let (a, b) = (d.join("a.exe"), d.join("b.exe"));
            std::fs::write(&a, b"MZ").unwrap();
            // Comme un antivirus : ouvert en lecture, sans laisser personne le renommer.
            let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(&a).unwrap();
            assert!(std::fs::rename(&a, &b).is_err());
            let j = std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(700));
                drop(held);
            });
            rename(&a, &b).unwrap();
            j.join().unwrap();
            assert!(b.exists() && rename(&a, &b).is_err());
            let _ = std::fs::remove_dir_all(d);
        }

        #[test]
        fn reads_the_web() {
            // Une page qui existe, avec une redirection ; une autre qui n'existe pas.
            let b = get("https://github.com/hidzaoihgfr/pulse/releases/latest/download/latest.json").unwrap();
            assert!(serde_json::from_slice::<serde_json::Value>(&b).unwrap()["version"].is_string());
            assert!(get("https://github.com/hidzaoihgfr/pulse/releases/latest/download/rien.json").unwrap_err().to_string().contains("404"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compares_versions() {
        assert!(newer("0.10.0", "0.9.2") && newer("1.0", "0.9.9") && !newer("0.2.0", "0.2.0") && !newer("", "0.1.0") && !newer("0.1.9", "0.2.0"));
    }

    #[test]
    fn trusts_only_its_own_page() {
        let sum = hex::encode(Sha256::digest(b"MZ programme"));
        let feed = |v: &str, url: &str| format!(r#"{{"version":"{v}","url":"{url}","sha256":"{sum}"}}"#).into_bytes();
        let ours = "https://github.com/hidzaoihgfr/GlassDesk/releases/download/v0.3.0/GlassDesk.exe";
        assert_eq!(read(&feed("0.2.0", ours), "0.2.0").unwrap(), None);
        let l = read(&feed("0.3.0", ours), "0.2.0").unwrap().unwrap();
        assert!(check(b"MZ programme", &l).is_ok() && check(b"MZ autre", &l).is_err());
        for bad in ["http://github.com/hidzaoihgfr/GlassDesk/releases/download/v0.3.0/GlassDesk.exe", "https://exemple.fr/GlassDesk.exe"] {
            assert!(read(&feed("0.3.0", bad), "0.2.0").is_err());
        }
        assert!(read(b"<html>", "0.2.0").is_err());
    }

    /// Chaque version explique ce qu'elle change.
    #[test]
    fn tells_what_is_new() {
        let mine = env!("CARGO_PKG_VERSION");
        assert!(news("0.0.1", mine).first().is_some_and(|(v, l)| *v == mine && !l.is_empty()));
        assert!(news(mine, mine).is_empty());
        // Deux versions d'un coup : les deux se lisent, la plus récente d'abord. Celles d'après, pas encore.
        let two: Vec<&str> = news("0.5.0", "0.6.0").iter().map(|n| n.0).collect();
        assert_eq!(two, ["0.6.0", "0.5.1"]);
        assert_eq!(news("", mine).len(), 3);
    }
}

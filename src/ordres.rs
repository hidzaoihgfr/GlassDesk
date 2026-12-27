//! Les ordres reçus de Pulse : « mets le fond d'écran Aurore », dit à Jarvis. Un petit message de Windows, sans réseau, et
//! rien d'autre que ce que la fenêtre de GlassDesk permet déjà.
use crate::config::{Choice, Config, Look};
use crate::fonds::SCENES;
use crate::systeme::Desk;
use parking_lot::Mutex;
use std::collections::HashMap;

/// Signature des ordres, la même dans Pulse.
pub const MARK: usize = 0x4A52_5631;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Reply {
    Done = 1,
    /// Ordre ou nom inconnu.
    Unknown = 2,
    /// Compris, mais impossible pour l'instant.
    Unable = 3,
}

/// Ce que le dernier ordre a changé, pour « retour ».
struct Before {
    look: Look,
    choice: Option<Choice>,
    own: HashMap<String, Option<Choice>>,
    everywhere: bool,
}
static BEFORE: Mutex<Option<Before>> = Mutex::new(None);

/// Sans accents ni majuscules, ni petits mots : « l'Aurore » et « aurore » se valent.
fn plain(s: &str) -> String {
    let s: String = s
        .to_lowercase()
        .chars()
        .map(|c| match c {
            'à' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'î' | 'ï' => 'i',
            'ô' | 'ö' => 'o',
            'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            c if c.is_alphanumeric() => c,
            _ => ' ',
        })
        .collect();
    s.split_whitespace().filter(|w| !["le", "la", "les", "l", "un", "une", "de", "du", "des", "d", "sur"].contains(w)).collect::<Vec<_>>().join(" ")
}

/// Le fond qui porte ce nom : une scène, ou un fichier ajouté.
pub fn named(name: &str, c: &Config) -> Option<Choice> {
    let wanted = plain(name);
    if wanted.is_empty() {
        return None;
    }
    let all: Vec<(String, Choice)> = SCENES.iter().map(|s| (plain(s.name), Choice::Scene(s.id.into()))).chain(c.mine.iter().map(|m| (plain(&m.name), Choice::Mine(m.file.clone())))).collect();
    let root = |w: &str| w.trim_end_matches(['s', 'x', 'e']).to_string();
    let words: Vec<String> = wanted.split(' ').map(root).collect();
    all.iter().find(|(n, _)| *n == wanted).or_else(|| all.iter().find(|(n, _)| words.iter().all(|w| n.split(' ').any(|x| root(x) == *w)))).map(|(_, c)| c.clone())
}

/// Le fond d'après, dans l'ordre de la fenêtre.
pub fn next(c: &Config) -> Choice {
    let all: Vec<Choice> = SCENES.iter().map(|s| Choice::Scene(s.id.into())).chain(c.mine.iter().map(|m| Choice::Mine(m.file.clone()))).collect();
    let at = c.choice.as_ref().and_then(|now| all.iter().position(|x| x == now)).map(|i| i + 1).unwrap_or(0);
    all[at % all.len()].clone()
}

fn keep(c: &Config) {
    *BEFORE.lock() = Some(Before { look: c.look, choice: c.choice.clone(), own: c.own.clone(), everywhere: c.everywhere });
}

/// Exécute un ordre : une ligne pour le verbe, une autre pour le nom s'il y en a un.
pub fn obey(d: &Desk, order: &str) -> Reply {
    let (verb, arg) = order.split_once('\n').unwrap_or((order, ""));
    let paper = |to: Option<Choice>| {
        {
            let mut c = d.shared.config.lock();
            keep(&c);
            c.choose(None, to);
        }
        d.show();
        Reply::Done
    };
    match verb.trim() {
        "la" => Reply::Done,
        "fond" if arg.trim().is_empty() => paper(None),
        "fond" => {
            let found = named(arg, &d.shared.config.lock());
            match found {
                Some(x) => paper(Some(x)),
                None => Reply::Unknown,
            }
        }
        "fond-suivant" => {
            let x = next(&d.shared.config.lock());
            paper(Some(x))
        }
        "pause" => {
            d.hold(arg.trim() == "1");
            Reply::Done
        }
        "veille" => {
            #[cfg(windows)]
            crate::win::economiseur::start(false);
            Reply::Done
        }
        "barre" => {
            let look = match arg.trim() {
                "ilot" => Look::Island,
                "transparente" => Look::Clear,
                "verre" => Look::Glass,
                "windows" => Look::Plain,
                _ => return Reply::Unknown,
            };
            {
                let mut c = d.shared.config.lock();
                keep(&c);
                c.look = look;
                c.save();
            }
            d.dress();
            Reply::Done
        }
        "retour" => {
            let Some(b) = BEFORE.lock().take() else { return Reply::Unable };
            {
                let mut c = d.shared.config.lock();
                (c.look, c.choice, c.own, c.everywhere) = (b.look, b.choice, b.own, b.everywhere);
                c.save();
            }
            d.show();
            d.dress();
            Reply::Done
        }
        _ => Reply::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Mine;

    fn scene(id: &str) -> Option<Choice> {
        Some(Choice::Scene(id.into()))
    }

    #[test]
    fn finds_a_wallpaper_by_its_name() {
        let mut c = Config::default();
        c.mine = vec![Mine { file: "a.mp4".into(), name: "Tokyo la nuit".into() }];
        for (said, want) in [("Aurore", scene("aurore")), ("l'aurore", scene("aurore")), ("pluie", scene("pluie")), ("verre", scene("verre")), ("ciel étoilé", scene("etoiles")), ("Soie noire", scene("soie")), ("Tokyo", Some(Choice::Mine("a.mp4".into())))] {
            assert_eq!(named(said, &c), want, "{said}");
        }
        assert_eq!(named("tartiflette", &c), None);
        assert_eq!(named("", &c), None);
    }

    #[test]
    fn goes_round_the_wallpapers() {
        let mut c = Config::default();
        let mut seen = vec![];
        for _ in 0..SCENES.len() {
            let n = next(&c);
            c.choice = Some(n.clone());
            seen.push(n);
        }
        assert_eq!(seen.first(), Some(&Choice::Scene("verre".into())));
        assert_eq!(next(&c), seen[0], "le tour est complet");
    }
}

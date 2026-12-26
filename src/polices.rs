//! Les polices. Celle de Windows, puis celles des autres écritures : un titre japonais, coréen ou plein de symboles se lit aussi.
//! Ces dernières sont lourdes : chacune n'est chargée que le jour où un texte en a besoin.
use eframe::egui::{FontData, FontDefinitions, FontFamily};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex};

const JAPANESE: usize = 0;
const CHINESE: usize = 1;
/// Celles de Windows, dans l'ordre où elles sont essayées.
const MORE: [&str; 6] = ["YuGothM.ttc", "msyh.ttc", "malgun.ttf", "LeelawUI.ttf", "Nirmala.ttc", "seguisym.ttf"];

/// Celles qu'il faut pour ce texte.
fn needed(text: &str) -> Vec<usize> {
    let japanese = text.chars().any(|c| matches!(c, '\u{3040}'..='\u{30ff}' | '\u{31f0}'..='\u{31ff}' | '\u{ff66}'..='\u{ff9f}'));
    let mut v: Vec<usize> = text
        .chars()
        .filter_map(|c| {
            Some(match c {
                '\u{0e00}'..='\u{0eff}' => 3,
                '\u{0900}'..='\u{0dff}' => 4,
                '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' | '\u{ac00}'..='\u{d7a3}' => 2,
                // Les mêmes signes servent au japonais et au chinois.
                '\u{2e80}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}' | '\u{20000}'..='\u{2ffff}' => if japanese { JAPANESE } else { CHINESE },
                '\u{2190}'..='\u{2bff}' | '\u{1d400}'..='\u{1d7ff}' | '\u{1f000}'..='\u{1f2ff}' => 5,
                _ => return None,
            })
        })
        .collect();
    v.sort();
    v.dedup();
    v
}

/// Celles déjà chargées. `None` : absente de ce PC.
type Known = [Option<Option<Arc<FontData>>>; MORE.len()];
static KNOWN: LazyLock<Mutex<Known>> = LazyLock::new(Mutex::default);
/// Change chaque fois qu'une police s'ajoute.
static VERSION: AtomicU32 = AtomicU32::new(0);

fn read(file: &str) -> Option<Arc<FontData>> {
    let folder = PathBuf::from(std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into())).join("Fonts");
    std::fs::read(folder.join(file)).ok().map(|b| Arc::new(FontData::from_owned(b)))
}
/// Charge ce qu'il faut pour écrire ce texte. À appeler depuis un fil à part : une grosse police prend un moment.
pub fn prepare(text: &str) {
    for i in needed(text) {
        if KNOWN.lock().unwrap()[i].is_none() {
            let f = read(MORE[i]);
            let mut k = KNOWN.lock().unwrap();
            if f.is_some() && k[i].is_none() {
                VERSION.fetch_add(1, Relaxed);
            }
            k[i] = Some(f);
        }
    }
}
pub fn version() -> u32 {
    VERSION.load(Relaxed)
}
/// Toutes celles que l'on a en ce moment.
pub fn all() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    static BASE: LazyLock<[Option<Arc<FontData>>; 2]> = LazyLock::new(|| [read("segoeui.ttf"), read("seguisb.ttf")]);
    for (name, data, family) in [("segoe", &BASE[0], FontFamily::Proportional), ("segoe-gras", &BASE[1], FontFamily::Name("gras".into()))] {
        let base = fonts.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
        let list = fonts.families.entry(family).or_insert(base);
        if let Some(d) = data {
            fonts.font_data.insert(name.into(), d.clone());
            list.insert(0, name.into());
        }
    }
    for (name, d) in MORE.iter().zip(KNOWN.lock().unwrap().iter()).filter_map(|(n, d)| Some((n, d.as_ref()?.as_ref()?))) {
        fonts.font_data.insert(name.to_string(), d.clone());
        fonts.families.values_mut().for_each(|l| l.push(name.to_string()));
    }
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_which_script_needs_which_font() {
        let of = |t: &str| needed(t).into_iter().map(|i| MORE[i]).collect::<Vec<_>>();
        assert!(of("Vidéo : l'été à Paris – YouTube… • 100 % 🎮").is_empty());
        assert!(of("Привет, Ελλάδα, שלום, مرحبا").is_empty());
        assert_eq!(of("僕のヒーローアカデミア"), ["YuGothM.ttc"]);
        assert_eq!(of("原神"), ["msyh.ttc"]);
        assert_eq!(of("방탄소년단 (BTS)"), ["malgun.ttf"]);
        assert_eq!(of("★ lofi │ 𝓬𝓱𝓲𝓵𝓵"), ["seguisym.ttf"]);
        assert_eq!(of("ไทย"), ["LeelawUI.ttf"]);
    }
}

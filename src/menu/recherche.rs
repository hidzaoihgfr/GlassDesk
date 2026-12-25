//! Trouver une application en tapant quelques lettres de son nom.

/// Le nom sans majuscules ni accents, les mots séparés par une seule espace.
pub fn plain(s: &str) -> String {
    let mut out = String::new();
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' => out.push('a'),
            'é' | 'è' | 'ê' | 'ë' => out.push('e'),
            'î' | 'ï' | 'í' | 'ì' => out.push('i'),
            'ô' | 'ö' | 'ó' | 'ò' | 'õ' => out.push('o'),
            'û' | 'ù' | 'ü' | 'ú' => out.push('u'),
            'ÿ' | 'ý' => out.push('y'),
            'ç' => out.push('c'),
            'ñ' => out.push('n'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            c if c.is_alphanumeric() || c == '+' || c == '#' => out.push(c),
            _ if !out.is_empty() && !out.ends_with(' ') => out.push(' '),
            _ => {}
        }
    }
    out.trim_end().to_string()
}

/// À quel point ce nom répond à ce qui est tapé. Plus c'est petit, mieux c'est. `None` : pas du tout.
/// `name` et `typed` sont déjà passés par `plain`.
pub fn rank(name: &str, typed: &str) -> Option<u32> {
    if typed.is_empty() {
        return Some(0);
    }
    if name == typed {
        return Some(0);
    }
    if name.starts_with(typed) {
        return Some(1);
    }
    if name.split(' ').any(|w| w.starts_with(typed)) {
        return Some(2);
    }
    // Chaque mot tapé commence un mot du nom, dans l'ordre : « vis cod » pour Visual Studio Code.
    let mut words = name.split(' ');
    if typed.contains(' ') && typed.split(' ').all(|t| words.any(|w| w.starts_with(t))) {
        return Some(3);
    }
    let first: String = name.split(' ').filter_map(|w| w.chars().next()).collect();
    if typed.len() > 1 && first.starts_with(typed) {
        return Some(3);
    }
    // « photoshop » trouve « Adobe Photoshop », « note » trouve « Bloc-notes », et les noms collés se retrouvent aussi.
    let (glued, all) = (name.replace(' ', ""), typed.replace(' ', ""));
    if glued.contains(&all) {
        return Some(4);
    }
    // Une lettre oubliée ou en trop : toutes celles tapées y sont, dans l'ordre, et pas trop éloignées.
    if all.chars().count() >= 3 {
        let (mut at, mut jumps, mut last) = (0usize, 0usize, None);
        let letters: Vec<char> = glued.chars().collect();
        for c in all.chars() {
            let i = letters[at..].iter().position(|l| *l == c)? + at;
            jumps += last.map_or(i, |l: usize| i - l - 1);
            (last, at) = (Some(i), i + 1);
        }
        if jumps <= 2 {
            return Some(5);
        }
    }
    None
}

/// Le nom du programme, tiré de son nom pour Windows : « cmd » pour l'invite de commandes, quelle que soit la langue.
pub fn program(id: &str) -> String {
    let last = id.rsplit(['\\', '/']).next().unwrap_or(id);
    let stem = match last.to_lowercase().strip_suffix(".exe") {
        Some(s) => s.to_string(),
        // « Microsoft.WindowsNotepad_8wekyb3d8bbwe!App » : ce qui compte est entre le point et le trait bas.
        None => last.split(['!', '_']).next().unwrap_or(last).rsplit('.').next().unwrap_or(last).to_string(),
    };
    plain(&stem)
}
/// Par le nom affiché d'abord, sinon par celui du programme.
pub fn rank_both(name: &str, program: &str, typed: &str) -> Option<u32> {
    rank(name, typed).or_else(|| rank(program, typed).filter(|r| *r < 5 && typed.len() > 2).map(|r| r + 6))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn best<'a>(typed: &str, names: &[&'a str]) -> Vec<&'a str> {
        let t = plain(typed);
        let mut v: Vec<(u32, &str)> = names.iter().filter_map(|n| rank(&plain(n), &t).map(|r| (r, *n))).collect();
        v.sort_by_key(|(r, n)| (*r, n.len()));
        v.into_iter().map(|(_, n)| n).collect()
    }
    const ALL: [&str; 12] = ["Bloc-notes", "Visual Studio Code", "Calculatrice", "Paramètres", "Discord", "Brave", "Steam", "Écho", "OBS Studio", "Adobe Photoshop 2026", "Notepad++", "Explorateur de fichiers"];

    #[test]
    fn forgets_accents_and_signs() {
        assert_eq!([plain("Paramètres"), plain("  Bloc-notes "), plain("Notepad++"), plain("Œuvre — Noël")], ["parametres", "bloc notes", "notepad++", "oeuvre noel"]);
    }

    #[test]
    fn finds_what_is_meant() {
        assert_eq!(best("disc", &ALL), ["Discord"]);
        assert_eq!(best("param", &ALL), ["Paramètres"]);
        assert_eq!(best("ECHO", &ALL), ["Écho"]);
        assert_eq!(best("vis cod", &ALL), ["Visual Studio Code"]);
        assert_eq!(best("vsc", &ALL), ["Visual Studio Code"]);
        assert_eq!(best("photosh", &ALL), ["Adobe Photoshop 2026"]);
        assert_eq!(best("fichiers", &ALL), ["Explorateur de fichiers"]);
        // Une lettre oubliée.
        assert_eq!(best("dscord", &ALL), ["Discord"]);
        assert_eq!(best("calcultrice", &ALL), ["Calculatrice"]);
        assert!(best("zzz", &ALL).is_empty());
    }

    #[test]
    fn knows_the_program_behind_the_name() {
        let ids = ["{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\\cmd.exe", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", "Chrome", "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel"];
        assert_eq!(ids.map(program), ["cmd", "windowsnotepad", "chrome", "immersivecontrolpanel"]);
        let ask = |name: &str, id: &str, t: &str| rank_both(&plain(name), &program(id), &plain(t));
        assert!(ask("Invite de commandes", ids[0], "cmd").is_some() && ask("Bloc-notes", ids[1], "notepad").is_some());
        assert!(ask("Bloc-notes", ids[1], "bloc") < ask("Bloc-notes", ids[1], "notepad"));
        assert!(ask("Paramètres", ids[3], "chrome").is_none());
    }

    #[test]
    fn puts_the_beginning_first() {
        // Le nom qui commence ainsi passe avant celui qui le contient.
        assert_eq!(best("note", &ALL), ["Notepad++", "Bloc-notes"]);
        assert_eq!(best("st", &ALL)[..2], ["Steam", "OBS Studio"]);
        // Deux lettres ne font pas trouver n'importe quoi.
        assert!(!best("ba", &ALL).contains(&"Brave"));
    }
}

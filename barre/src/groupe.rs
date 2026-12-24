//! Où sont les applications dans la barre, parmi tout ce que Windows y range.

/// Un élément rangé avec les applications : son genre, et ses bords gauche et droit.
pub struct Item {
    pub kind: String,
    pub left: f32,
    pub right: f32,
}

/// Seulement les boutons. Windows range aussi ici la météo, et des éléments sans rien dedans qui vont parfois jusqu'à l'horloge.
pub fn is_app(i: &Item) -> bool {
    i.kind.ends_with("Button") && i.kind != "Taskbar.AugmentedEntryPointButton" && (8.0..480.0).contains(&(i.right - i.left))
}

/// Du premier au dernier bouton du plus grand groupe : un bouton isolé à l'autre bout de la barre n'en fait pas partie.
pub fn span(items: &[Item]) -> Option<(f32, f32)> {
    let mut all: Vec<(f32, f32)> = items.iter().filter(|i| is_app(i)).map(|i| (i.left, i.right)).collect();
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut groups: Vec<(f32, f32, usize)> = vec![];
    for (l, r) in all {
        match groups.last_mut() {
            Some(g) if l - g.1 < 48.0 => (g.1, g.2) = (g.1.max(r), g.2 + 1),
            _ => groups.push((l, r, 1)),
        }
    }
    groups.into_iter().rev().max_by_key(|g| g.2).map(|g| (g.0, g.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn at(kind: &str, left: f32, wide: f32) -> Item {
        Item { kind: kind.into(), left, right: left + wide }
    }
    fn apps(from: f32, n: usize) -> Vec<Item> {
        let mut v = vec![at("Taskbar.ExperienceToggleButton", from, 44.0)];
        v.extend((1..n).map(|k| at("Taskbar.TaskListButton", from + 44.0 * k as f32, 44.0)));
        v
    }

    #[test]
    fn goes_from_the_first_to_the_last_app() {
        assert_eq!(span(&apps(700.0, 9)), Some((700.0, 1096.0)));
        assert_eq!(span(&[]), None);
    }

    /// Vu chez quelqu'un : le verre allait jusqu'au bord droit de l'écran.
    #[test]
    fn ignores_what_is_not_a_button() {
        let mut v = apps(763.0, 9);
        v.push(at("Taskbar.TaskbarExtensionElement", 1159.0, 761.0));
        assert_eq!(span(&v), Some((763.0, 1159.0)));
        v.push(at("Taskbar.SomethingButton", 1159.0, 761.0));
        assert_eq!(span(&v), Some((763.0, 1159.0)));
    }

    #[test]
    fn leaves_out_a_lonely_button_and_the_weather() {
        let mut v = apps(6.0, 5);
        v.push(at("Taskbar.AugmentedEntryPointButton", 1500.0, 160.0));
        v.push(at("Taskbar.ExperienceToggleButton", 1700.0, 44.0));
        assert_eq!(span(&v), Some((6.0, 226.0)));
    }

    #[test]
    fn keeps_the_search_box() {
        let mut v = apps(400.0, 1);
        v.push(at("SearchUx.SearchUI.SearchBoxButton", 446.0, 224.0));
        v.push(at("Taskbar.TaskListButton", 672.0, 44.0));
        assert_eq!(span(&v), Some((400.0, 716.0)));
    }
}

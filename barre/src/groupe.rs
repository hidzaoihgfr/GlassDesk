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

/// Du premier au dernier bouton du plus grand groupe. Ce qui n'est pas un bouton peut relier deux voisins, comme la recherche
/// entre le menu Démarrer et les applications, mais n'agrandit jamais le groupe.
pub fn span(items: &[Item]) -> Option<(f32, f32)> {
    struct Group {
        end: f32,
        left: f32,
        right: f32,
        apps: usize,
    }
    let mut all: Vec<&Item> = items.iter().filter(|i| i.right - i.left < 480.0).collect();
    all.sort_by(|a, b| a.left.total_cmp(&b.left));
    let mut groups: Vec<Group> = vec![];
    for i in all {
        if !groups.last().is_some_and(|g| i.left - g.end < 48.0) {
            groups.push(Group { end: i.left, left: f32::MAX, right: f32::MIN, apps: 0 });
        }
        if let Some(g) = groups.last_mut() {
            g.end = g.end.max(i.right);
            if is_app(i) {
                (g.left, g.right, g.apps) = (g.left.min(i.left), g.right.max(i.right), g.apps + 1);
            }
        }
    }
    groups.into_iter().rev().filter(|g| g.apps > 0).max_by_key(|g| g.apps).map(|g| (g.left, g.right))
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
        // Le même élément, à d'autres places possibles.
        for (left, wide) in [(0.0, 1920.0), (1159.0, 224.0), (1696.0, 224.0), (700.0, 63.0)] {
            let mut v = apps(763.0, 9);
            v.push(at("Taskbar.TaskbarExtensionElement", left, wide));
            assert_eq!(span(&v), Some((763.0, 1159.0)), "{left} {wide}");
        }
    }

    /// Relevé sur un vrai Windows, avec la recherche en toutes lettres.
    #[test]
    fn goes_over_the_search_box() {
        let mut v = vec![at("Taskbar.ExperienceToggleButton", 290.0, 45.0), at("Taskbar.TaskbarExtensionElement", 335.0, 224.0)];
        v.extend(apps(559.0, 4));
        assert_eq!(span(&v), Some((290.0, 735.0)));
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

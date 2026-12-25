//! Où sont les applications dans la barre, parmi tout ce que Windows y range.

/// Un élément rangé avec les applications : son genre, et ses bords gauche et droit.
pub struct Item {
    pub kind: String,
    pub left: f32,
    pub right: f32,
}

/// Seulement les boutons. Windows range aussi ici la météo, et parfois toute la droite de la barre, jusqu'à l'horloge.
pub fn is_app(i: &Item) -> bool {
    i.kind.ends_with("Button") && i.kind != "Taskbar.AugmentedEntryPointButton" && !i.kind.starts_with("SystemTray.") && (8.0..480.0).contains(&(i.right - i.left))
}

/// Un élément de la barre, tel qu'on le parcourt : son genre, son nom, et ce qu'il contient.
pub trait Node: Sized {
    fn kind(&self) -> String;
    fn name(&self) -> String;
    fn inside(&self) -> Vec<Self>;
}

/// Ce que Windows range à droite, de gauche à droite, avec son nom. `true` : c'est l'heure.
/// Selon sa version, il le range à côté des applications, ou parmi elles : on le cherche dans toute la barre.
pub fn tray<N: Node>(top: N) -> Vec<(N, String, bool)> {
    fn holds<N: Node>(e: &N, kind: &str, depth: u32) -> bool {
        e.inside().iter().any(|c| c.kind() == kind || depth > 0 && holds(c, kind, depth - 1))
    }
    fn walk<N: Node>(e: &N, depth: u32, out: &mut Vec<(N, String, bool)>) {
        for c in e.inside() {
            let kind = c.kind();
            if kind.starts_with("SystemTray.") && !kind.ends_with("Frame") {
                let name = c.name();
                let clock = name == "NotificationCenterButton" || name == "SecondaryClockStack" || holds(&c, "SystemTray.DateTimeIconContent", 16);
                if !name.starts_with("ShowDesktop") {
                    out.push((c, name, clock));
                }
            } else if depth > 0 && !kind.ends_with("Button") {
                walk(&c, depth - 1, out);
            }
        }
    }
    let mut out = vec![];
    walk(&top, 16, &mut out);
    out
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

    /// Sur les Windows récents, la droite de la barre est rangée avec les applications : elle ne fait jamais partie de l'îlot,
    /// même quand elles arrivent jusqu'à elle.
    #[test]
    fn stops_before_the_clock() {
        let mut v = apps(400.0, 28);
        v.push(at("Taskbar.TaskbarExtensionElement", 1632.0, 288.0));
        v.push(at("SystemTray.OmniButton", 1640.0, 60.0));
        assert_eq!(span(&v), Some((400.0, 1632.0)));
    }

    /// Un arbre écrit à la main : genre, nom, contenu.
    #[derive(Clone)]
    struct Fake(&'static str, &'static str, Vec<Fake>);
    impl Node for Fake {
        fn kind(&self) -> String {
            self.0.into()
        }
        fn name(&self) -> String {
            self.1.into()
        }
        fn inside(&self) -> Vec<Fake> {
            self.2.clone()
        }
    }
    fn wrap(kinds: &[&'static str], inside: Vec<Fake>) -> Fake {
        let mut v = inside;
        for k in kinds.iter().rev() {
            v = vec![Fake(k, "", v)];
        }
        v.remove(0)
    }
    /// Ce qu'il y a à droite, et l'heure telle que Windows l'écrit.
    fn right() -> Fake {
        let date = wrap(&["Grid", "ContentPresenter", "SystemTray.IconView", "Grid", "SystemTray.DateTimeIconContent"], vec![]);
        let all = vec![
            Fake("SystemTray.Stack", "NotifyIconStack", vec![]),
            Fake("SystemTray.NotificationAreaIcons", "NotificationAreaIcons", vec![]),
            Fake("SystemTray.Stack", "MainStack", vec![]),
            Fake("SystemTray.OmniButton", "ControlCenterButton", vec![Fake("SystemTray.IconView", "", vec![])]),
            Fake("SystemTray.OmniButton", "NotificationCenterButton", vec![date]),
            Fake("SystemTray.Stack", "ShowDesktopStack", vec![]),
        ];
        Fake("SystemTray.SystemTrayFrame", "", vec![Fake("Windows.UI.Xaml.Controls.StackPanel", "SystemTrayFrameGrid", all)])
    }
    fn list(right: Vec<Fake>) -> Fake {
        let mut v = vec![Fake("Taskbar.ExperienceToggleButton", "LaunchListButton", vec![]), Fake("Taskbar.TaskListButton", "", vec![Fake("SystemTray.Trap", "", vec![])])];
        v.extend(right);
        Fake("Taskbar.TaskbarFrame", "", vec![Fake("Windows.UI.Xaml.Controls.Grid", "RootGrid", vec![Fake("Taskbar.TaskbarBackground", "", vec![]), Fake("Microsoft.UI.Xaml.Controls.ItemsRepeater", "TaskbarFrameRepeater", v)])])
    }

    #[test]
    fn finds_the_right_side_wherever_it_is() {
        let names = |t: Fake| tray(t).into_iter().map(|(_, n, clock)| format!("{n}{}", if clock { " : l'heure" } else { "" })).collect::<Vec<_>>();
        let all = ["NotifyIconStack", "NotificationAreaIcons", "MainStack", "ControlCenterButton", "NotificationCenterButton : l'heure"];
        // À côté des applications, comme sur les machines d'essai.
        let old = Fake("ScrollViewer", "", vec![Fake("Windows.UI.Xaml.Controls.Grid", "", vec![list(vec![]), right()])]);
        assert_eq!(names(old), all);
        // Parmi elles, comme sur les Windows récents.
        let new = wrap(&["ScrollViewer", "ScrollContentPresenter", "Border"], vec![list(vec![wrap(&["Taskbar.TaskbarExtensionElement", "ContentPresenter"], vec![right()])])]);
        assert_eq!(names(new), all);
        // Une heure dont le nom aurait changé se reconnaît à ce qu'elle contient. Et sans rien à droite, rien.
        let other = Fake("Grid", "", vec![Fake("SystemTray.Stack", "Autre", vec![wrap(&["Grid", "SystemTray.DateTimeIconContent"], vec![])])]);
        assert_eq!(names(other), ["Autre : l'heure"]);
        assert!(names(list(vec![])).is_empty());
    }

    #[test]
    fn keeps_the_search_box() {
        let mut v = apps(400.0, 1);
        v.push(at("SearchUx.SearchUI.SearchBoxButton", 446.0, 224.0));
        v.push(at("Taskbar.TaskListButton", 672.0, 44.0));
        assert_eq!(span(&v), Some((400.0, 716.0)));
    }
}

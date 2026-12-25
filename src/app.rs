//! Ce que la fenêtre, le fond d'écran et la barre des tâches partagent.
use crate::config::Config;
use parking_lot::Mutex;

/// Où en est le fond d'écran.
#[derive(Clone, Debug, PartialEq, Default)]
pub enum Status {
    #[default]
    Off,
    Loading,
    Playing,
    /// Arrêté, et pourquoi.
    Paused(&'static str),
    Failed(String),
}

/// Où en est la barre des tâches.
#[derive(Clone, Debug, PartialEq, Default)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Bar {
    /// Laissée telle quelle.
    #[default]
    Plain,
    Working,
    Dressed,
    /// Une ancienne version la tient encore : elle est à relancer une fois.
    Stale,
    Failed(String),
}

#[derive(Default)]
pub struct Shared {
    pub config: Mutex<Config>,
    pub bar: Mutex<Bar>,
}

/// Un écran, tel que la fenêtre le montre.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    pub key: String,
    pub name: String,
    pub main: bool,
    /// Celui d'Écho : un ordinateur portable.
    pub echo: bool,
    /// Gauche, haut, largeur, hauteur, en points.
    pub at: [f32; 4],
    /// Windows y montre-t-il une barre des tâches ?
    pub bar: bool,
}

/// L'état de plusieurs écrans, résumé en un seul : le souci d'abord.
pub fn sum(all: impl Iterator<Item = Status>) -> Status {
    let rank = |s: &Status| match s {
        Status::Failed(_) => 4,
        Status::Playing => 3,
        Status::Loading => 2,
        Status::Paused(_) => 1,
        Status::Off => 0,
    };
    all.max_by_key(rank).unwrap_or_default()
}

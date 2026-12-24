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
    Failed(String),
}

#[derive(Default)]
pub struct Shared {
    pub config: Mutex<Config>,
    pub bar: Mutex<Bar>,
}

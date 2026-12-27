//! GlassDesk : la barre des tâches transparente et le fond d'écran animé de Windows 11.
#![cfg_attr(all(windows, not(feature = "essai")), windows_subsystem = "windows")]
#![cfg_attr(not(windows), allow(dead_code))]

mod app;
mod bascule;
mod chiffres;
mod config;
#[cfg(all(windows, feature = "essai"))]
mod essai;
mod fonds;
mod journal;
mod maj;
mod menu;
mod morceau;
mod ordres;
mod polices;
mod systeme;
mod ui;
mod verre;
#[cfg(windows)]
mod win;

use std::sync::mpsc::channel;
use std::sync::Arc;

/// Demandes venues de l'icône près de l'horloge, d'un autre GlassDesk ou d'une mise à jour.
#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum Order {
    Open,
    Quit,
    /// Une nouvelle version est prête.
    Update,
}

fn main() {
    #[cfg(windows)]
    let args: Vec<String> = std::env::args().skip(1).collect();
    #[cfg(windows)]
    if let Some(code) = task(&args) {
        std::process::exit(code);
    }
    // Alt + Tab ou le menu seuls, sur la machine de développement.
    #[cfg(not(windows))]
    if let Ok(what) = std::env::var("GLASSDESK_BASCULE") {
        return bascule::apercu::run(&what);
    }
    #[cfg(not(windows))]
    if let Ok(what) = std::env::var("GLASSDESK_MENU") {
        return menu::apercu::run(&what);
    }
    journal::open(config::folder());
    #[cfg(windows)]
    let only = {
        win::init_process();
        let quiet = args.iter().any(|a| a == win::depot::QUIET);
        match win::depot::settle() {
            Ok(true) => return,
            Ok(false) => {}
            // Mieux vaut fonctionner depuis les téléchargements que pas du tout.
            Err(e) => journal!("installation impossible : {e:#}"),
        }
        let leaving = args.iter().any(|a| a == win::depot::AFTER);
        let Some(o) = win::zone::only(quiet, std::time::Duration::from_secs(if leaving { 15 } else { 0 })) else { return };
        o
    };
    journal!("GlassDesk {} ouvert", env!("CARGO_PKG_VERSION"));
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut settings = config::Config::load();
    // Une version prise la dernière fois passe devant, avant que tout commence.
    #[cfg(windows)]
    match maj::place(&mut settings) {
        Ok(true) => {
            drop(only);
            return again(!args.iter().any(|a| a == win::depot::QUIET));
        }
        Ok(false) => {}
        Err(e) => journal!("mise à jour : {e:#}"),
    }
    let shared = Arc::new(app::Shared { config: parking_lot::Mutex::new(settings), ..Default::default() });
    let desk = systeme::Desk::start(shared.clone());
    let (_tell, orders) = channel::<Order>();

    #[cfg(windows)]
    {
        maj::tidy();
        maj::start(shared.clone(), _tell.clone());
        let zone = win::zone::Zone::start(desk.clone(), _tell).map_err(|e| journal!("icône près de l'horloge : {e:#}")).ok();
        let mut open = !args.iter().any(|a| a == win::depot::QUIET);
        let (last, seen) = loop {
            let left = if open { ui::run(desk.clone(), &orders) } else { None };
            if let Some(o) = left {
                break (o, open);
            }
            let Some(z) = &zone else { break (Order::Quit, open) };
            if open {
                let mut c = shared.config.lock();
                if !std::mem::replace(&mut c.told, true) {
                    c.save();
                    z.tell();
                }
            }
            match orders.recv() {
                Ok(Order::Open) => open = true,
                Ok(o) => break (o, false),
                Err(_) => break (Order::Quit, false),
            }
        };
        drop(zone);
        // Le bureau redevient comme avant : la barre d'abord, puis le fond.
        desk.close();
        journal!("GlassDesk fermé");
        drop(only);
        // En quittant aussi, une version prête prend sa place : elle servira la prochaine fois.
        if let Err(e) = maj::place(&mut shared.config.lock()) {
            journal!("mise à jour : {e:#}");
        }
        // Même ratée, une mise à jour ne laisse pas ce PC sans GlassDesk.
        if last == Order::Update {
            again(seen);
        }
        // Des fils attendent encore (téléchargements) : rien à en garder.
        std::process::exit(0);
    }
    #[cfg(not(windows))]
    ui::run(desk, &orders);
}

/// Relance le GlassDesk installé, qui attendra que celui-ci ait fini de partir.
#[cfg(windows)]
fn again(seen: bool) {
    let args: &[&str] = if seen { &[win::depot::AFTER] } else { &[win::depot::AFTER, win::depot::QUIET] };
    if let Err(e) = win::depot::launch(args) {
        journal!("{e:#}");
    }
}

/// Tâches lancées sans fenêtre. Renvoie le code de sortie, ou `None` pour un lancement ordinaire.
#[cfg(windows)]
fn task(args: &[String]) -> Option<i32> {
    let first = args.first().map(String::as_str).unwrap_or("");
    match first {
        "--desinstaller" => Some(match win::depot::remove() {
            Ok(()) => {
                if !args.iter().any(|a| a == win::depot::QUIET) {
                    win::zone::say("GlassDesk a été retiré de ce PC.");
                }
                0
            }
            Err(e) => {
                win::zone::say(&format!("GlassDesk n'a pas pu être retiré.\n\n{e:#}"));
                1
            }
        }),
        #[cfg(feature = "essai")]
        _ if first.starts_with("--essai-") => Some(essai::run(first, &args[1..])),
        _ => None,
    }
}

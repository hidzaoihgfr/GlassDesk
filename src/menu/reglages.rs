//! Les réglages de Windows, avec les mots qu'on tape pour les trouver.
use super::recherche::plain;

/// Son nom, de quoi l'ouvrir, et d'autres mots pour la même chose, sans accents.
pub const ALL: &[(&str, &str, &str)] = &[
    ("Affichage", "ms-settings:display", "ecran resolution luminosite moniteur echelle hdr rotation"),
    ("Éclairage nocturne", "ms-settings:nightlight", "nuit lumiere bleue orange yeux"),
    ("Paramètres graphiques", "ms-settings:display-advancedgraphics", "carte graphique gpu performance jeux"),
    ("Son", "ms-settings:sound", "volume audio micro casque enceinte haut parleur sortie"),
    ("Mélangeur de volume", "ms-settings:apps-volume", "son application audio"),
    ("Notifications", "ms-settings:notifications", "ne pas deranger alertes"),
    ("Alimentation et batterie", "ms-settings:powersleep", "veille energie eteindre ecran batterie"),
    ("Stockage", "ms-settings:storagesense", "disque espace place nettoyage liberer"),
    ("Multitâche", "ms-settings:multitasking", "fenetres ancrer bureaux virtuels"),
    ("Informations sur le PC", "ms-settings:about", "systeme version nom processeur memoire ram a propos specifications"),
    ("Bluetooth et appareils", "ms-settings:bluetooth", "casque manette souris appairer connecter"),
    ("Imprimantes et scanners", "ms-settings:printers", "imprimer impression scanner"),
    ("Souris", "ms-settings:mousetouchpad", "pointeur vitesse curseur molette"),
    ("Pavé tactile", "ms-settings:devices-touchpad", "touchpad trackpad gestes"),
    ("Saisie", "ms-settings:typing", "clavier correction orthographe frappe"),
    ("USB", "ms-settings:usb", "cle peripherique"),
    ("Réseau et Internet", "ms-settings:network-status", "connexion reseau internet etat"),
    ("Wi-Fi", "ms-settings:network-wifi", "wifi sans fil box reseau internet"),
    ("Ethernet", "ms-settings:network-ethernet", "cable reseau ip dns"),
    ("VPN", "ms-settings:network-vpn", "reseau prive"),
    ("Mode avion", "ms-settings:network-airplanemode", "couper reseau"),
    ("Point d'accès sans fil mobile", "ms-settings:network-mobilehotspot", "partage connexion hotspot"),
    ("Proxy", "ms-settings:network-proxy", "reseau serveur mandataire"),
    ("Arrière-plan", "ms-settings:personalization-background", "fond ecran bureau image"),
    ("Couleurs", "ms-settings:colors", "theme sombre clair accentuation transparence"),
    ("Écran de verrouillage", "ms-settings:lockscreen", "verrouiller image session"),
    ("Thèmes", "ms-settings:themes", "apparence curseur bureau icones"),
    ("Polices", "ms-settings:fonts", "ecriture caracteres"),
    ("Barre des tâches", "ms-settings:taskbar", "icones alignement barre"),
    ("Applications installées", "ms-settings:appsfeatures", "desinstaller supprimer programme logiciel ajouter"),
    ("Applications par défaut", "ms-settings:defaultapps", "navigateur ouvrir avec associer"),
    ("Applications au démarrage", "ms-settings:startupapps", "demarrage lancer ouverture session"),
    ("Fonctionnalités facultatives", "ms-settings:optionalfeatures", "ajouter fonctionnalite"),
    ("Vos informations", "ms-settings:yourinfo", "compte profil photo microsoft"),
    ("Options de connexion", "ms-settings:signinoptions", "mot de passe code pin empreinte hello"),
    ("Autres utilisateurs", "ms-settings:otherusers", "compte famille ajouter"),
    ("Date et heure", "ms-settings:dateandtime", "horloge fuseau"),
    ("Langue et région", "ms-settings:regionlanguage", "clavier azerty qwerty pays"),
    ("Mode jeu", "ms-settings:gaming-gamemode", "performance jeux"),
    ("Game Bar", "ms-settings:gaming-gamebar", "xbox manette"),
    ("Captures", "ms-settings:gaming-gamedvr", "enregistrer video jeu clip"),
    ("Accessibilité", "ms-settings:easeofaccess-display", "taille texte loupe contraste"),
    ("Confidentialité du micro", "ms-settings:privacy-microphone", "microphone autoriser acces"),
    ("Confidentialité de la caméra", "ms-settings:privacy-webcam", "webcam autoriser acces"),
    ("Localisation", "ms-settings:privacy-location", "position gps"),
    ("Windows Update", "ms-settings:windowsupdate", "mise a jour mises maj"),
    ("Récupération", "ms-settings:recovery", "reinitialiser reparer uefi bios demarrage avance"),
    ("Activation", "ms-settings:activation", "licence cle produit"),
    ("Résolution des problèmes", "ms-settings:troubleshoot", "depannage probleme reparer"),
    ("Pour les développeurs", "ms-settings:developers", "mode developpeur"),
    ("Presse-papiers", "ms-settings:clipboard", "copier coller historique"),
    ("Bureau à distance", "ms-settings:remotedesktop", "controler distance"),
    ("Panneau de configuration", "control.exe", "ancien reglages parametres"),
    ("Programmes et fonctionnalités", "appwiz.cpl", "desinstaller supprimer logiciel"),
    ("Connexions réseau", "ncpa.cpl", "carte reseau adaptateur ip"),
    ("Options d'alimentation", "powercfg.cpl", "performances elevees energie"),
    ("Son, ancien panneau", "mmsys.cpl", "audio lecture enregistrement micro"),
    ("Paramètres système avancés", "SystemPropertiesAdvanced.exe", "proprietes variables environnement performances"),
    ("Protection du système", "SystemPropertiesProtection.exe", "restauration point restaurer"),
    ("Gestionnaire de périphériques", "devmgmt.msc", "pilote driver materiel"),
    ("Gestion des disques", "diskmgmt.msc", "partition formater volume"),
    ("Services", "services.msc", "demarrer arreter"),
    ("Planificateur de tâches", "taskschd.msc", "automatique programmer"),
    ("Observateur d'événements", "eventvwr.msc", "journal erreur"),
    ("Éditeur du Registre", "regedit.exe", "registre cle base"),
    ("Configuration du système", "msconfig.exe", "demarrage mode sans echec boot"),
    ("Informations système", "msinfo32.exe", "materiel carte mere bios"),
    ("Diagnostic DirectX", "dxdiag.exe", "carte graphique directx pilote"),
    ("Version de Windows", "winver.exe", "numero build"),
];

/// Ceux qui répondent à ce qui est tapé, et à quel point : plus c'est petit, mieux c'est.
pub fn find(typed: &str) -> Vec<(u32, usize)> {
    let typed = plain(typed);
    let words: Vec<&str> = typed.split(' ').collect();
    // Trois lettres au moins, sauf pour un nom entier : « son », « vpn ».
    if typed.chars().count() < 3 {
        return vec![];
    }
    let mut v: Vec<(u32, usize)> = ALL
        .iter()
        .enumerate()
        .filter_map(|(i, (name, open, more))| {
            let (name, tool) = (plain(name), open.split('.').next().filter(|_| !open.contains(':')).unwrap_or(""));
            let rank = if name == typed || tool == typed {
                0
            } else if name.starts_with(&typed) || tool.starts_with(&typed) {
                1
            } else if words.iter().all(|w| name.split(' ').any(|n| n.starts_with(w))) {
                2
            } else if words.iter().all(|w| name.split(' ').chain(more.split(' ')).any(|n| n == *w)) {
                2
            } else if words.iter().all(|w| w.len() > 2 && name.split(' ').chain(more.split(' ')).any(|n| n.starts_with(w))) {
                3
            } else {
                return None;
            };
            Some((rank, i))
        })
        .collect();
    v.sort();
    v
}
pub fn name(open: &str) -> Option<&'static str> {
    ALL.iter().find(|a| a.1 == open).map(|a| a.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_a_setting() {
        let first = |t: &str| find(t).first().map(|(_, i)| ALL[*i].0);
        for (typed, name) in [("son", "Son"), ("bluetooth", "Bluetooth et appareils"), ("wifi", "Wi-Fi"), ("résolution", "Résolution des problèmes"), ("luminosité", "Affichage"), ("désinstaller", "Applications installées"), ("mot de passe", "Options de connexion"), ("mise à jour", "Windows Update"), ("msconfig", "Configuration du système"), ("pilote", "Gestionnaire de périphériques"), ("fond écran", "Arrière-plan"), ("vpn", "VPN")] {
            assert_eq!(first(typed), Some(name), "{typed}");
        }
        assert!(find("so").is_empty() && find("zzz").is_empty() && find("hwinfo").is_empty());
    }

    #[test]
    fn is_well_written() {
        let mut seen = std::collections::HashSet::new();
        for (name, open, more) in ALL {
            assert!(seen.insert(open) && !name.is_empty(), "{open}");
            assert_eq!(plain(more), *more, "{name}");
        }
        assert_eq!(super::name("ms-settings:sound"), Some("Son"));
    }
}

# Pour Claude

## Réponses
- Le moins de mots possible. Quand « oui » ou « non » et quelques mots suffisent, s'arrêter là : « Oui, je peux le faire. »
- N'en dire plus que si c'est demandé, ou s'il y a un choix à faire, un risque ou un problème à signaler.

## Style
- Toujours du verre (« glace »), toujours sombre : noir et blanc, reflets et liserés lumineux.
- Une petite fenêtre, tout au même endroit, sans barre sur le côté : un mini-écran où l'on clique sur ce qu'on veut changer.

## Déjà en place
- Un compte GitHub existe et il est relié à Claude : ne jamais proposer d'en créer un.

## Technique
- L'explorateur garde `barre.dll` ouverte jusqu'à ce qu'il redémarre, et n'en accepte qu'une à la fois. Dès que `barre/` sait faire quelque chose de nouveau : donner un nouveau nom à sa fenêtre (`CLASS`), et l'ajouter en tête de `KNOWN` dans `src/win/barre.rs`.
- Le menu Démarrer : `src/menu/` le dessine (visible sans Windows : `GLASSDESK_MENU=` et `GLASSDESK_IMAGES=dossier` au lancement), `src/win/menu.rs` l'ouvre, `src/win/touche.rs` guette la touche, `barre/src/porte.rs` prend les clics du bouton, `src/win/dessus.rs` fait venir la barre par-dessus un jeu. Tout ce qui empêche GlassDesk de répondre doit laisser le menu de Windows s'ouvrir.
- La recherche du menu : `src/menu/partout.rs` note les noms de tout ce qui s'ouvre et y cherche, `src/menu/reglages.rs` connaît les réglages de Windows, `src/win/partout.rs` parcourt les disques et répond au menu, qui ne l'attend jamais. Trois fils : l'un répond avec ce qu'il a en mémoire, un autre parcourt (en passant après tout le monde, arrêté dès qu'un jeu est devant), le dernier vérifie et va chercher les images, car un disque endormi met des secondes à répondre. Les disques sont relus toutes les deux heures à l'ouverture du menu, ou aussitôt quand un nom n'existe nulle part. Seuls les noms sont gardés, sur ce PC, dans `noms.bin`.
- Alt + Tab : `src/bascule/` le dessine, `src/win/alttab.rs` lit les touches, `src/win/ouvertes.rs` fait la liste des fenêtres, `src/win/bascule.rs` montre le tout. Même règle que le menu : dès qu'il ne répond plus, celui de Windows revient.
- Les notifications, le panneau de l'heure, et celui du son et du Wi-Fi : `barre/src/panneaux.rs` les habille, dans d'autres programmes de Windows que la barre, `src/win/panneaux.rs` y fait entrer la même bibliothèque. « ShellExperienceHost » vit enfermé et dort presque toujours : on n'y entre qu'à son réveil. « ShellHost » (son et Wi-Fi, depuis la 24H2) n'est prêt qu'à sa première ouverture. Le flou et les couleurs de Windows y sont réglés sur place, jamais remplacés, pour lui être rendus tels qu'il les veut. Dès que cela change : un nouveau nom pour leur `CLASS` (aux deux endroits), et l'ancien dans `OLD`. Ne jamais lire, noter ni garder ce que disent les notifications.
- Les dossiers : `dossiers/` est une bibliothèque à part, que l'explorateur charge, et `src/win/dossiers.rs` l'y fait entrer, dans chaque programme qui montre une fenêtre de dossier (Windows en ouvre parfois un autre que celui de la barre). `fenetres.rs` met le flou de Windows derrière toute la fenêtre, `peinture.rs` change la liste et le volet en verre quand ils arrivent à l'écran et dessine les lignes choisies, `pixels.rs` fait les calculs (essayés sans Windows), `morceaux.rs` habille le haut, l'accueil et le volet « Détails » (WinUI 3). Ne jamais y remplacer ni ôter un pinceau de Windows : changer sa couleur sur place, sinon l'explorateur tombe. Ne jamais rester branché sur WinUI : depuis la 25H2, tant que quelqu'un l'écoute, Windows garde en mémoire chaque fenêtre fermée (21 Mo). On s'y branche le temps d'un regard, puis on suit les morceaux soi-même. Dès que cela change : un nouveau nom pour `CLASS` (`dossiers/src/lib.rs` et `src/win/dossiers.rs`), l'ancien dans `OLD`, et celui de la version d'essai « suivante ». Seulement quand Windows est en sombre : ses textes noirs ne se liraient pas.
- Sur GitHub, Windows n'a pas de carte graphique et remplace le flou par une couleur unie : `ForceEffectMode` à 2, puis relancer `dwm`, le lui fait dessiner. Les plantages de l'explorateur s'y lisent avec `cdb`.
- L'écran de veille : `scenes/veille.wgsl` le dessine, `src/chiffres.rs` prépare l'heure et la date, `src/win/economiseur.rs` le montre. Il ne doit jamais empêcher l'écran de s'éteindre.
- Publier : un envoi sur `main` dont le message commence par « Publier », avec le numéro changé dans `Cargo.toml` et `NOUVEAUTES.md`.

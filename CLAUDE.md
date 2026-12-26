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
- Alt + Tab : `src/bascule/` le dessine, `src/win/alttab.rs` lit les touches, `src/win/ouvertes.rs` fait la liste des fenêtres, `src/win/bascule.rs` montre le tout. Même règle que le menu : dès qu'il ne répond plus, celui de Windows revient.
- L'écran de veille : `scenes/veille.wgsl` le dessine, `src/chiffres.rs` prépare l'heure et la date, `src/win/economiseur.rs` le montre. Il ne doit jamais empêcher l'écran de s'éteindre.
- Publier : un envoi sur `main` dont le message commence par « Publier », avec le numéro changé dans `Cargo.toml` et `NOUVEAUTES.md`.

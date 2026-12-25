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
- Publier : un envoi sur `main` dont le message commence par « Publier », avec le numéro changé dans `Cargo.toml` et `NOUVEAUTES.md`.

# Une vidéo YouTube est une publication, avec ses sous-titres

## Status

proposed

Une vidéo YouTube se partage pour ne pas avoir à la regarder. Sa Fiche doit donc couvrir toutes les
paroles, et garder ce que l'écran montre sans que la voix le dise.

Les essais ont porté sur trois vidéos, de 8 à 47 minutes.

- **Une publication comme une autre** : son identité est `youtube` et l'identifiant de la vidéo.
  Toutes les formes d'un lien mènent à la même Entrée. Les chaînes et les playlists sont refusées.
- **Les sous-titres d'abord** : ils sont lus dans la langue d'origine, jamais dans une traduction ni
  un doublage. Sur la vidéo d'essai, la transcription locale a raté la moitié des passages. Elle ne
  sert que sans sous-titres.
- **Des repères de temps dans les paroles** : le Modèle peut ainsi situer ce qu'il rapporte.
- **Les paroles en un seul appel** : découper puis réunir, ou relire en plusieurs messages, n'a pas
  retrouvé plus de faits, même sur 47 minutes.
- **L'écran juste avant qu'il change** : au-delà de 3 minutes de vidéo, une Frame prise à un
  changement montre souvent une diapositive encore vide. Parmi les écrans complets, la Capture garde
  ceux qui ajoutent le plus de texte, 40 au plus. Cette règle vaut pour toute longue vidéo.
- **Les métadonnées sont triées** : la réponse complète de `yt-dlp` contient l'adresse IP du PC.

YouTube demande un moteur JavaScript à `yt-dlp`. Le paquet Nix utilise Deno. L'AppImage utilise Node,
qu'elle embarque déjà.

YouTube donne chaque format en deux séries, et refuse souvent en plein téléchargement ceux de la série
`VISIONOS`. Mnésie prend l'autre d'abord, puis essaie celle-ci. `yt-dlp` avance sans attendre nixpkgs
(`packaging/yt-dlp.nix`) : celui d'août ne lisait déjà plus la vidéo d'essai en décembre.

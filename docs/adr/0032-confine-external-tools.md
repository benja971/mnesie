# Les outils externes sont enfermés par le noyau

## Status

proposed

`ffmpeg`, `yt-dlp`, `tesseract` et les lecteurs de PDF ouvrent des fichiers reçus d'Internet, avec tous
les droits de l'utilisateur. Une faille chez l'un d'eux donnait la bibliothèque, les clés et le reste du
dossier personnel.

- **Landlock et seccomp**, plutôt que `bubblewrap` ou un conteneur : rien à installer, aucun droit
  particulier, et les mêmes règles avec Nix et dans l'AppImage.
- **Au mieux du noyau** : un noyau ancien applique les règles qu'il connaît. Refuser de lancer l'outil
  priverait de captures un PC qui marchait.
- **`parakeet-cli` reste libre** : il a besoin de la carte graphique, et ne lit que du son déjà converti.

Le détail, et ce qui reste possible, est dans [Les outils enfermés](../security/outils-enfermes.md).

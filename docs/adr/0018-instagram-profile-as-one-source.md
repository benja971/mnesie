# Garder un profil Instagram comme une seule Source

## Status

accepted

Partager un profil Instagram publie une Fiche : le compte, ses sujets, son style. La Capture lit la page publique du profil, sans compte ni cookie, et conserve la bio, les 12 posts que cette page contient (légende et adresse) et leurs couvertures. Aucun de ces posts n'est capturé. L'app les montre sur la Fiche du profil, et « Garder » en fait un Envoi ordinaire, avec sa vidéo, sa transcription et sa propre Fiche.

Instagram ne met les données du profil que dans la réponse à une ouverture de page par un navigateur. `scriptor-binary-acquirer --as-page` envoie donc les en-têtes d'une telle ouverture, avec les mêmes protections que tout autre téléchargement.

## Considered Options

- Capturer les 12 posts d'office : rejeté, car la bibliothèque se remplirait de posts que personne n'a choisis, avec 12 vidéos à télécharger et à transcrire.
- `yt-dlp` : rejeté, car son extracteur de profils ne marche plus.
- Se connecter avec un compte Instagram : rejeté, car le compte risque d'être bloqué. Un profil privé échoue donc, avec sa raison.
- La page `/embed/` du profil : écartée, car elle n'a que 6 posts et pas de bio. Elle peut servir de secours si la page change.
- Ouvrir la page dans le PageRenderer : écarté, car une seule requête suffit.

## Consequences

L'identité d'un profil est `@nom` : ses liens, avec ou sans paramètre de suivi, mènent à la même Fiche. Une capture fait 14 requêtes au plus.

`posts` reconnaît un profil dans l'app. Sa nature reste `reel` dans les messages, car une app installée avant les profils ne sait pas afficher une nature inconnue.

Les posts affichés sont ceux du jour de la Capture. Partager de nouveau un profil déjà décrit ne les met pas à jour.

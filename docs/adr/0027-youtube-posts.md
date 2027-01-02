# Un post YouTube se lit sur sa page, sans ses commentaires

## Status

proposed

Une chaîne YouTube publie aussi des posts : un texte, avec des images, un sondage, un quiz, une vidéo ou une playlist. `yt-dlp` ne les lit pas. La Capture lit donc la page publique du post, sans compte, comme celle d'un profil Instagram ([ADR 0018](0018-instagram-profile-as-one-source.md)).

- **Une publication YouTube comme une vidéo** : son identité est `youtube` et l'identifiant du post, qu'aucune vidéo ne peut avoir.
- **Les images entières** : la page donne des images recadrées en carré, qui coupent parfois leur titre. La Capture demande la même image entière, 1 600 pixels au plus.
- **Ce qui est joint est écrit dans la légende** : les choix d'un sondage, les réponses d'un quiz avec la bonne, ou le titre et l'adresse d'une vidéo. La recherche les trouve ainsi sans rien changer ailleurs. La vidéo jointe n'est pas capturée : la garder est un autre Envoi.
- **Le texte des images** : il est lu comme celui d'un carrousel Instagram.
- **Les compteurs sont laissés** : ils changent à chaque lecture. YouTube ne donne pas les résultats d'un sondage sans compte.

## Considered Options

- Garder la page comme une page web : rejeté, car il n'en reste qu'un début de texte, sans auteur ni image.
- Lire le bloc `ld+json` de la page : rejeté, car il ne contient ni sondage, ni quiz, ni vidéo jointe.
- Garder les commentaires les plus appréciés : non retenu ici. Il faudrait un appel de plus à YouTube, par une interface non documentée.

## Consequences

Un post sans rien de lisible, comme un post réservé aux membres, échoue avec sa raison. Un post qui en partage un autre échoue aussi : aucun exemple réel n'a pu être lu.

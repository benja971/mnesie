# Un renvoi complète la Fiche sans la refaire

## Status

accepted

Envoyer de nouveau une Source déjà gardée mène à sa Fiche. Rien n'est relu ni redemandé au modèle distant,
sauf si la description manque. L'app dit « Déjà gardé le… ».

- **Reconnaître une page** : deux adresses sont la même sans tenir compte de `http`, de `www`, du `/`
  final, ni des paramètres de suivi. `ref`, `ref_src` et `si` sont ignorés pour comparer, mais restent dans
  l'adresse ouverte, car un site peut s'en servir. Tout autre paramètre distingue deux pages.
- **Suivre une redirection** : l'adresse finale n'est connue qu'après lecture. Si elle mène à une page
  déjà gardée, la Capture en cours est abandonnée et l'ancienne sert.
- **Garder les notes** : une note donnée avec un Envoi suit celle de la Fiche. Le téléphone montre
  l'ancienne quand il connaît la Fiche : la note corrigée la remplace alors, et son message porte
  `record_id` et `share_id`. Deux notes mises à la suite peuvent dépasser la limite de 2 000 caractères :
  refuser la seconde la perdrait sans que la personne le sache. Une telle note se corrige sans s'allonger.

## Considered Options

- Changer l'identité des pages pour l'adresse finale : rejeté, car les annotations, les retraits et les
  copies des téléphones portent l'ancienne.
- Relire la page à chaque renvoi : rejeté, car une page disparue ou payante remplacerait une bonne Capture.
- Lire `rel="canonical"` : écarté, car c'est une indication du site, parfois fausse.

## Consequences

Une page qui a changé garde sa première version, tant qu'aucune action ne permet de la relire. Les pages
gardées en double avant ce choix le restent : l'utilisateur peut en retirer une.

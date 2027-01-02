# Une page se relit sur demande, dans la même Fiche

## Status

accepted

Un renvoi mène à la Fiche déjà là (ADR 0024). Une page web a pu changer depuis : l'app propose alors
« Relire la page », sans jamais le faire d'elle-même, car un renvoi est souvent un simple oubli.

- **Une seule Entrée** : la relecture ajoute une Capture à la même Source. La note, le thème et la date
  d'ajout restent. L'app montre jusqu'à trois versions remplacées ; toutes restent sur le PC.
- **Rien de neuf, rien de gardé** : si le texte lu est le même, la Capture est abandonnée et le modèle
  distant n'est pas appelé. Le HTML ne compte pas, car il change souvent sans que la page change.
- **Une bonne version n'est pas remplacée** par une page disparue, en erreur, ou qui redirige ailleurs,
  par exemple vers une connexion.
- **Politique** : le mode `refresh` de `duplicate_mode` porte ces règles. `create` garde les siennes.
- **Téléphone** : il envoie `reread` avec `record_id`. L'état revient dans un `share_status` qui porte
  `is_reread` et la Capture obtenue.

## Considered Options

- Une deuxième Fiche par relecture : rejeté. Deux Fiches proches se disputeraient les premiers résultats,
  et la note ne serait que sur l'une.
- Relire à chaque renvoi : rejeté, car cela coûte une visite du site, et parfois une description, pour rien.

## Consequences

Un changement visible seulement dans les images ou la mise en page n'est pas gardé : l'app dit
seulement que le texte n'a pas changé.
Une page qui affiche une connexion ou un bandeau à la même adresse, sans erreur, devient la version
montrée : l'ancienne reste lisible dessous. La recherche trouve encore la Fiche par les mots d'une ancienne
version. Tant que la nouvelle version n'est pas décrite, la Fiche montre la dernière version décrite.

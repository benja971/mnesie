# Suspendre les descriptions quand l'IA est bloquée

## Status

accepted

Une clé refusée, un crédit épuisé, un modèle inconnu, une adresse refusée ou un trousseau verrouillé ne se règlent pas en réessayant. Cette décision complète l'ADR 0016.

- **Ces échecs n'usent pas les tentatives.** La Fiche attend, avec la raison `blocked`. Si l'IA a répondu à d'autres Fiches depuis, le refus vient du contenu et compte comme un échec ordinaire.
- **Une seule description par heure sert d'essai**, tant que la dernière réponse de l'IA est un de ces échecs. Quand la clé ne se lit pas, Mnésie la cherche toutes les minutes sans rien demander à l'IA.
- **Tout repart dès que la personne agit** : elle change d'IA, touche à `config.toml`, ou réussit un essai dans la page IA.
- **Décrire une Fiche déjà gardée** est une demande notée dans `descriptions-wanted.json`. La reprise la traite une Fiche à la fois, avec les mêmes tentatives que les autres.

## Considered Options

- Lancer un Job par Fiche demandée : rejeté, car cent Workers appelleraient l'IA en même temps.
- Garder l'état « bloquée » dans un fichier : rejeté, car les Jobs le disent déjà.

## Consequences

Un nouveau partage demande quand même sa description tout de suite : c'est aussi un essai.

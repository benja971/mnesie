# Rechercher par Source et non par Énoncé

## Status

accepted

La Recherche de connaissance retourne un Résultat par Source, représenté par l'Énoncé qui contient le plus de mots de la Requête. Les mots peuvent venir de plusieurs Énoncés de la même Source. Chaque mot augmente le score, mais aucun n'est obligatoire : une Source doit en contenir au moins la moitié. Cette décision remplace la règle « tous les mots dans le même Énoncé » de la première spec. Sur 21 requêtes réelles, cette règle en laissait 11 sans aucun Résultat.

## Considered Options

- Garder un Résultat par Énoncé et rendre les mots optionnels : rejeté, car une seule Source peut occuper toute la première page.
- Classer d'abord par nombre de mots trouvés : rejeté, car un mot courant compterait autant que le sujet. BM25 donne déjà plus de poids aux mots rares.
- Ajouter des embeddings : reporté, car la recherche lexicale atteint la cible sur les Sources décrites.

## Consequences

Deux États observés d'un même post restent actifs et cherchables, comme le demande l'ADR-0007, mais ne donnent plus qu'un Résultat. Les autres Énoncés se lisent dans la Fiche référencée. L'Index change de version : il faut lancer `scriptor knowledge index rebuild` après la mise à jour.

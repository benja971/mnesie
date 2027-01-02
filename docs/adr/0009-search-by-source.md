# Rechercher par Source et non par Énoncé

## Status

accepted

La Recherche de connaissance retourne un Résultat par Source, représenté par l'Énoncé qui contient le plus de mots de la Requête. Les mots peuvent venir de plusieurs Énoncés de la même Source. Chaque mot augmente le score, mais aucun n'est obligatoire. Les points seuls donnent l'ordre. Une Source qui contient moins de la moitié des mots est signalée comme résultat faible, sans passer derrière. Dès trois mots utiles, une Source qui n'en contient qu'un n'est pas retournée. Cette décision remplace la règle « tous les mots dans le même Énoncé » de la première spec. Sur 21 requêtes réelles, cette règle en laissait 11 sans aucun Résultat.

## Considered Options

- Garder un Résultat par Énoncé et rendre les mots optionnels : rejeté, car une seule Source peut occuper toute la première page.
- Classer d'abord par nombre de mots trouvés : rejeté, car un mot courant compterait autant que le sujet. BM25 donne déjà plus de poids aux mots rares.
- Écarter les Sources qui contiennent moins de la moitié des mots : essayé puis abandonné, car un souvenir imprécis donnait une page vide.
- Faire passer devant les Sources qui contiennent la moitié des mots : appliqué d'abord, puis retiré. Une phrase complète contient des mots absents de la bonne Fiche, qui passait alors derrière des Fiches moins bien notées.
- Exiger une part des mots, ou de leur rareté, pour ne rien retourner quand le sujet est absent : mesuré puis rejeté, car aucun seuil ne sépare une phrase vague d'un sujet absent. Deux mots trouvés écartent une partie des sujets absents sans perdre de bon Résultat.
- Ajouter des embeddings : reporté, car la recherche lexicale atteint la cible sur les Sources décrites.

## Consequences

Une Requête est une phrase complète ou des mots-clés. Les mots sans sujet d'une phrase parlée sont ignorés : rares dans les Fiches, ils vaudraient plus que le sujet. Un mot qui a aussi un sujet reste comparé (« son », « font », « sans »). Deux mots utiles voisins (« graphiques animés », « tableau de bord ») ajoutent un bonus où qu'ils soient dans la Requête : exiger la Requête entière ne récompensait que les mots-clés. « ai » est ignoré seulement après une lettre élidée, car « AI » est un sujet.

Deux États observés d'un même post restent actifs et cherchables, comme le demande l'ADR-0007, mais ne donnent plus qu'un Résultat. Les autres Énoncés se lisent dans la Fiche référencée. L'Index change de version : il faut lancer `mnesie knowledge index rebuild` après la mise à jour.

Le titre et la note de la personne sont comparés comme un Énoncé. Un mot du titre ajoute ses propres points : sinon « tarifs », cité une fois dans une description, passe devant une Fiche dont le titre parle de tarification. Le nom du compte et le texte lu à l'écran ont un poids réduit : un compte se retrouve, sans que son nom passe devant un sujet. Une note modifiée reconstruit l'Index.

Chaque Résultat porte ses raisons (`why`) : les mots trouvés, leur forme, leur origine et leurs points, puis les mots absents. Les points classent la Source ; ils ne sont pas recalculés pour l'affichage.

Les règles de la partie détaillée sont comparées aussi, avec le poids réduit du texte lu à l'écran. Un mot présent seulement dans une règle retrouve sa Source, représentée par cette règle. Ce que la Source ne précise pas n'est pas comparé : ce serait la retrouver pour ce qu'elle ne dit pas.

L'Index garde aussi ce qui présente et trie une Source : titre, thème, compte, outils, date d'ajout et Captures. Un Index d'une version précédente se refait à la première lecture, sans commande. Un Index d'une version suivante reste une erreur : une ancienne commande ne doit pas défaire le travail d'une nouvelle.

# La partie détaillée est un Dérivé à part

## Status

proposed

Une Fiche courte suffit pour un souvenir. Elle perd en revanche les règles et les valeurs d'un
tutoriel ou d'un guide de design. Allonger toutes les Fiches rendrait les souvenirs pénibles à lire.

Le Modèle distant écrit donc toujours la même Fiche courte et classe la Source. Si ce n'est pas un
souvenir, un second Job écrit la Partie détaillée. Le bouton « Détailler » la demande pour le reste.

- **Dans le doute, détailler** : un détail en trop gêne moins qu'une information perdue. Trois codes
  couleur ou cotes en pixels suffisent, même si le Modèle a répondu « souvenir ».
- **Un Dérivé séparé** : la Fiche s'affiche sans attendre, et un détail raté ne la fait pas perdre.
- **Lire, puis écrire** : le serveur accepte quatre images par appel. Les images sont lues par
  groupes, puis le détail est écrit d'après les textes et ces lectures.
- **Les lectures sont publiées telles quelles** : le Modèle perd des valeurs quand il rédige. Le
  texte lu reste à côté de son image, qui fait foi. L'ordre des images relie une lecture à la
  sienne, jamais un numéro donné par le Modèle.
- **L'origine d'un point est calculée** : le Modèle répond « dit » presque partout. Un point est « dit »
  ou « écrit » seulement si toutes ses valeurs se trouvent dans les paroles et la légende, ou dans le
  texte lu. Sinon, l'app n'affiche pas d'origine.
- **Les fichiers partagés n'ont pas de détail** : ils ne partent jamais vers le Modèle distant.
  Depuis l'ADR 0033, ils en ont un si la personne permet leur envoi.

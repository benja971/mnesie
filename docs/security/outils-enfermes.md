# Les outils enfermés

`ffmpeg`, `ffprobe`, `yt-dlp`, `tesseract`, `pdftotext`, `pdfinfo` et `pdftoppm` lisent des contenus
reçus d'Internet, dans des formats compliqués. `src/confine.rs` les lance avec le strict nécessaire :
une faille chez l'un d'eux ne donne pas le reste du PC.

## Ce que chacun peut faire

| | Autorisé |
| --- | --- |
| Lire | Les programmes et réglages du système, et les fichiers donnés en arguments |
| Écrire | Le dossier de sa Capture ou de son cache, et un dossier personnel vide, effacé à la fin |
| Réseau | Rien. Pour `yt-dlp` seul : le web (TCP 80 et 443), les noms de domaine et le proxy réglé |
| Environnement | Une courte liste de variables. Jamais une clé, ni l'adresse du bus de session |

Le noyau applique ces règles, avec Landlock et seccomp. Aucun droit particulier n'est demandé. Elles
passent aux programmes que l'outil lance, comme `ffmpeg` depuis `yt-dlp`.

## Ce qui reste possible

- Un outil peut abîmer la Capture en cours, qui n'est pas encore publiée.
- Il peut lire `/etc` et les dossiers du `PATH`, sauf le dossier personnel lui-même.
- Il peut changer les droits ou la date d'un fichier qui t'appartient, mais pas le lire ni l'écrire.
- `yt-dlp` peut joindre une adresse du réseau local sur les ports 80 et 443 : Landlock filtre les
  ports, pas les adresses. Il peut aussi envoyer de l'UDP.

Un noyau plus ancien applique moins de règles, et l'outil se lance quand même :

| Avant Linux | Ce qui manque |
| --- | --- |
| 6.12 | Un outil peut arrêter tes autres programmes |
| 6.7 | `yt-dlp` peut joindre tous les ports. Les autres outils n'ont toujours aucun réseau |
| 5.13, ou Landlock coupé | Les fichiers ne sont pas protégés. Mnésie l'écrit dans son journal |

## Ce qui n'est pas enfermé

- `parakeet-cli`, qui a besoin de la carte graphique. Il ne lit que le son déjà converti par `ffmpeg`.
- Le navigateur qui ouvre les pages web : il a son propre bac à sable, et ses
  [règles d'accès au web](safe-web.md).
- `curl`, vers le relais et le modèle distant.

## Ajouter un outil

Dans une Capture, passer par `ResourceBudget::confined_output`. Ailleurs, par `confine::output`. Un
fichier à lire doit être un argument à lui seul : un chemin glissé dans une option est refusé.

Un programme installé par `pipx` marche : le dossier où mène son lien est lisible. Installé par
`pip install --user`, il ne trouve pas ses modules, car le dossier personnel lui est caché.

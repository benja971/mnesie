# L'app sur le PC

`mnesie serve` ouvre l'app sur `http://localhost:8420` : bibliothèque, en liste ou en
grille, recherche et ajout d'un lien. Elle n'est visible que depuis cet ordinateur.

`mnesie-desktop` l'affiche dans sa propre fenêtre, avec son icône et son entrée dans le
lanceur. L'AppImage le contient et démarre le service avec lui. Avec Nix, les deux
[s'installent à part](nix.md).

Un lien vers Instagram s'ouvre dans le navigateur par défaut.

Pour ouvrir la fenêtre à chaque démarrage du PC, active « Ouvrir Mnésie au démarrage du PC » dans
les Paramètres. Le bureau doit lire `~/.config/autostart`, ce que Sway seul ne fait pas.

Dépose des PDF, du Markdown ou du texte n'importe où dans la fenêtre : ils rejoignent ta bibliothèque.

Les flèches choisissent une fiche, puis une touche agit dessus :

| Touche | Action |
| --- | --- |
| <kbd>C</kbd> | Copier la fiche pour Claude, avec ses images clés |
| <kbd>J</kbd> | Choisir les images à joindre |
| <kbd>I</kbd> | Copier l'image, ou celle que la vidéo ouverte affiche |
| <kbd>L</kbd> | Copier le lien |
| <kbd>O</kbd> | Voir l'original |
| <kbd>N</kbd> | Écrire une note |
| <kbd>X</kbd> | Choisir plusieurs fiches, pour les copier ensemble |
| <kbd>A</kbd> | Ajouter un lien, et voir ce qui est en cours ou a échoué |
| <kbd>Espace</kbd> | Voir l'image ou la vidéo en grand |
| <kbd>Échap</kbd> | Revenir en arrière |

Le clic droit et le bouton ⋯ de la fiche montrent les mêmes actions. <kbd>Ctrl</kbd> <kbd>K</kbd> ouvre la recherche : les
actions s'y font avec <kbd>Ctrl</kbd>, comme <kbd>Ctrl</kbd> <kbd>C</kbd>. Dans la fenêtre,
<kbd>Ctrl</kbd> <kbd>N</kbd> ajoute un lien, <kbd>Ctrl</kbd> <kbd>+</kbd> et <kbd>Ctrl</kbd> <kbd>-</kbd> règlent le zoom, <kbd>F11</kbd> le
plein écran, et <kbd>Ctrl</kbd> <kbd>Q</kbd> quitte.

`mnesie-desktop --search` ouvre la recherche seule, par-dessus les autres fenêtres, et la
referme si elle est ouverte. Relie cette commande à une touche dans les réglages de ton bureau.
Par exemple, avec niri :

```kdl
Mod+Space repeat=false { spawn "mnesie-desktop" "--search"; }
```

Un lien Instagram ou YouTube ajouté dans l'app est capturé puis décrit, par le Provider distant
s'il est configuré, sinon par le Provider local. Les notes et les thèmes choisis sont
enregistrés à côté des Captures, dans `annotations/`, sans les modifier.

## Installer, mettre à jour, retirer

| Commande | Effet |
| --- | --- |
| `mnesie` | Ouvre la fenêtre. Le service local démarre et s'arrête avec elle |
| `<AppImage> --install` | Installe ou met à jour, sans ouvrir la fenêtre |
| `mnesie --uninstall` | Retire l'app, sans toucher à la bibliothèque |

Pour mettre à jour, ouvre la nouvelle AppImage d'un double clic. La commande `mnesie` est dans
`~/.local/bin`.

L'AppImage se monte avec FUSE, présent sur la plupart des bureaux Linux. Si `fusermount3`
manque, installe le paquet `fuse3`, ou lance le fichier avec `--appimage-extract-and-run`.

L'essai automatique couvre Ubuntu 22.04, 24.04 et 26.04, Debian 12, Fedora 43 et Arch, sur un
écran virtuel. Une carte NVIDIA avec le pilote propriétaire affiche la fenêtre sans
accélération. Alpine et les PC ARM ne sont pas essayés.

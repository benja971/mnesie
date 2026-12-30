# Une AppImage construite depuis les paquets Nix

## Status

accepted

`nix build .#appimage` produit un seul fichier qui marche sur un Linux x86-64 sans Nix. Il contient la commande, la fenêtre et leurs outils, avec leurs bibliothèques, glibc et mesa compris. Il ne dépend donc ni de la distribution, ni de sa version. L'installation par Nix ne change pas.

Les binaires de Nix cherchent leurs fichiers dans `/nix/store`, qu'un visiteur n'a pas. `relocate.py` réécrit chaque `/nix/store/<empreinte>` en `/proc/self/fd/99/<empreinte courte>`, de même longueur. `launcher.c` prend la place de chaque programme : il ouvre le dossier de l'AppImage sur le descripteur 99, puis charge le vrai programme.

## Considered Options

- Monter `/nix/store` dans un espace de noms, comme `nix-appimage` : rejeté. Ubuntu refuse ces espaces aux programmes ordinaires depuis la version 23.10.
- Assembler les bibliothèques d'une vieille Ubuntu, comme `linuxdeploy` : rejeté. GTK 4.12 et WebKitGTK 6 demandent une distribution récente, donc une glibc trop neuve pour les autres. Il faudrait aussi tenir à jour deux listes de dépendances.
- `sharun`, qui embarque aussi glibc et mesa : l'idée du chargement sans `execve` en vient. Il part de paquets Arch, sans versions figées, et ne traite pas les chemins inscrits dans WebKitGTK.
- Flatpak : le meilleur choix pour le pilote graphique, NVIDIA compris. Mais Ubuntu ne l'installe pas, la commande et le MCP y sont moins simples à lancer, et la capture lit des fichiers partout dans le dossier personnel.
- Paquets `.deb` et `.rpm` : rejetés, car il en faudrait un par version de distribution.

## Consequences

Le rendu des pages web passe par Firefox seul. Le Chromium du paquet Nix est « Chrome for Testing », que les conditions de Google ne permettent pas de redistribuer. Lightpanda, Deno, les pilotes Vulkan et fdk-aac sont aussi absents. `licenses/` donne la liste des paquets, leurs licences et leurs sources.

La vue web n'est pas isolée du reste du PC, car WebKitGTK demande pour cela les espaces de noms qu'Ubuntu refuse. La fenêtre n'ouvre que `localhost:8420`, dont la politique de contenu interdit tout autre site. Le risque restant est une vidéo capturée qui exploiterait une faille du décodeur. `ffmpeg` lit déjà ces mêmes vidéos, sans isolement, au moment de la capture.

La fenêtre démarre `scriptor serve` et l'arrête en se fermant. Si un service répond déjà, elle l'utilise. Une capture en cours continue : son Worker garde l'AppImage montée jusqu'à sa fin.

Un programme qui ferme ses descripteurs puis en lance un autre par un chemin réécrit échoue. C'est le cas de GLib pour `gio-launch-desktop`, d'où `GIO_LAUNCH_DESKTOP` dans `AppRun`. Une nouvelle dépendance peut poser le même problème : `packaging/appimage/test.sh` doit passer.

Le Modèle de transcription n'est pas embarqué. Il doublerait presque la taille du fichier, et resterait à télécharger à chaque mise à jour. L'app le télécharge au premier lancement : voir l'ADR 0019.

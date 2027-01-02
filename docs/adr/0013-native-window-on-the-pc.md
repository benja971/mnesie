# Une fenêtre Rust pour l'app du PC

## Status

accepted

`apps/desktop/` contient `mnesie-desktop`, un programme Rust qui ouvre l'app dans sa propre fenêtre, avec GTK 4 et WebKitGTK 6. Il affiche la page de `mnesie serve` : les écrans restent ceux de `packages/interface/`, comme le décide l'ADR 0012. Le paquet Nix `desktop` y ajoute l'icône et l'entrée du lanceur.

## Considered Options

- « Installer » depuis Chrome : rejeté, car l'app dépend alors d'un navigateur précis et de son profil.
- Electron : les vidéos y sont lues sans greffon. Il pèse environ 380 Mo de plus que le CLI, contre 270 Mo pour WebKitGTK et ses greffons, sans compter le pilote graphique décrit plus bas. Mais il apporte Node et un second moteur Chromium pour une seule fenêtre.
- Tauri ou wry : même moteur WebKitGTK, mais par GTK 3. Leur intérêt est de viser plusieurs systèmes et de relier la page à du code Rust. Mnésie ne vise ici que Linux, et la page parle déjà à `mnesie serve` par HTTP.
- Réécrire les écrans en GTK : rejeté pour la raison de l'ADR 0012.
- Démarrer `mnesie serve` depuis la fenêtre : rejeté, car le service tourne déjà en continu. La fenêtre l'attend et réessaie chaque seconde. Dans l'AppImage, c'est `AppRun` qui le démarre : voir l'[ADR 0014](0014-appimage-from-the-nix-packages.md).

## Consequences

Le moteur est WebKit, pas Chromium : un écran nouveau doit marcher dans les deux. `mnesie-desktop-test` pilote la vraie fenêtre à la souris et au clavier, et lit l'écran. Il vérifie qu'une vidéo H.264 avec du son AAC avance.

WebKitGTK lit les vidéos avec GStreamer, dont le paquet doit fournir les greffons. `gst-libav` apporte les décodeurs de FFmpeg, déjà présent avec le CLI : ils lisent plus de profils H.264 que ceux des autres greffons.

La fenêtre ne sort jamais de `http://localhost:8420`. Un autre site s'ouvre dans le navigateur par défaut, et toute adresse qui n'est ni `http` ni `https` est refusée. Elle ne garde sur le disque que sa taille.

`mnesie-desktop --search` ouvre la recherche seule, dans une petite fenêtre du même programme. Le raccourci global est celui du bureau : une application Wayland ne peut pas en poser un partout de la même façon. Cette fenêtre est cachée, jamais fermée. Elle revient ainsi sans attendre, et ce qui vient d'être copié reste collable : sous Wayland, le presse-papiers disparaît avec le programme qui l'a rempli. En contrepartie, après une première recherche, Mnésie reste en mémoire quand sa fenêtre principale est fermée. `Ctrl Q` l'arrête.

Une page web ne sait copier qu'une image à la fois. La page confie donc la copie d'une fiche à la fenêtre, qui met deux formes dans le presse-papiers : le texte, avec le chemin des images, et la liste des fichiers. Claude Code lit la première, un navigateur prend la seconde. Mnésie ouverte dans un navigateur ne copie que le texte.

La fenêtre n'a pas de barre de titre : la page monte jusqu'en haut, et son en-tête sert à la déplacer ou, d'un double clic, à l'agrandir. GTK pose les boutons par-dessus, ceux que le bureau demande, toujours à droite. La page connaît leur largeur et leur laisse la place. Elle garde aussi ses préférences, comme la vue en grille, d'une ouverture à l'autre.

Le paquet embarque son pilote graphique, mesa, et son lanceur l'impose à WebKitGTK. Sur NixOS, le pilote du système peut être lié à une glibc plus récente que celle du paquet : il ne se charge pas et la vue web s'arrête en boucle. En contrepartie, une carte que mesa ne gère pas, comme une NVIDIA avec le pilote propriétaire, est rendue sans accélération. Le navigateur ouvert par un lien ne reçoit pas ces variables. Mesa et LLVM ajoutent environ 850 Mo, sauf s'ils sont déjà sur le PC.

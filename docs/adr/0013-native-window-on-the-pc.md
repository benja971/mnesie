# Une fenêtre Rust pour l'app du PC

## Status

accepted

`desktop/` contient `scriptor-desktop`, un programme Rust qui ouvre l'app dans sa propre fenêtre, avec GTK 4 et WebKitGTK 6. Il affiche la page de `scriptor serve` : les écrans restent ceux de `app/`, comme le décide l'ADR 0012. Le paquet Nix `desktop` y ajoute l'icône et l'entrée du lanceur.

## Considered Options

- « Installer » depuis Chrome : rejeté, car l'app dépend alors d'un navigateur précis et de son profil.
- Electron : les vidéos y sont lues sans greffon, mais il ajoute environ 380 Mo au paquet du CLI, contre 270 Mo pour WebKitGTK et ses greffons, et il apporte Node pour une seule fenêtre.
- Tauri ou wry : même moteur WebKitGTK, mais par GTK 3. Leur intérêt est de viser plusieurs systèmes et de relier la page à du code Rust. Scriptor ne vise ici que Linux, et la page parle déjà à `scriptor serve` par HTTP.
- Réécrire les écrans en GTK : rejeté pour la raison de l'ADR 0012.
- Démarrer `scriptor serve` depuis la fenêtre : rejeté, car le service tourne déjà en continu. La fenêtre l'attend et réessaie chaque seconde.

## Consequences

Le moteur est WebKit, pas Chromium : un écran nouveau doit marcher dans les deux. `scriptor-desktop-test` pilote la vraie fenêtre à la souris et au clavier, et lit l'écran. Il vérifie qu'une vidéo H.264 avec du son AAC avance.

WebKitGTK lit les vidéos avec GStreamer, dont le paquet doit fournir les greffons. `gst-libav` apporte les décodeurs de FFmpeg, déjà présent avec le CLI : ils lisent plus de profils H.264 que ceux des autres greffons.

La fenêtre ne sort jamais de `http://localhost:8420`. Un autre site s'ouvre dans le navigateur par défaut, et toute adresse qui n'est ni `http` ni `https` est refusée. Elle ne garde sur le disque que sa taille.

# Tout marche après un double clic

## Status

accepted

Sur un PC, ouvrir l'AppImage suffit. Aucune des commandes d'avant (`--install`, `--download-model`, `relay join`, `device pair`, `sync`) n'est plus nécessaire. Elles restent, pour Nix et pour qui préfère un terminal.

**Installation.** Lancée sans argument, l'AppImage se copie dans `~/.local/bin`, avec son entrée de lanceur, puis ouvre la fenêtre. Une version plus récente remplace l'installée, jamais l'inverse : l'entrée de lanceur note la version. Si une commande `scriptor` d'une autre origine existe, comme un paquet Nix, rien n'est installé.

**Modèle de transcription.** `scriptor serve` et `scriptor sync` le téléchargent en arrière-plan s'il manque, et l'app montre l'avancement. Un échec est retenté après une minute, là où il s'était arrêté. `curl` hérite du verrou du téléchargement : il peut finir après la fermeture de la fenêtre sans qu'un second écrive dans le même fichier. Une configuration qui nomme un autre Modèle n'est pas concernée.

**Vidéos reçues avant le Modèle.** Leur Fiche sort tout de suite, sans les paroles, et leur Capability `transcription` porte le code `transcription_model_missing`. Quand le Modèle arrive, `capture reextract` en fait une nouvelle Capture depuis les médias conservés, puis les Fiches sont refaites par les mêmes Providers qu'au partage. Une vidéo à la fois, après les nouveaux Envois.

**Téléphone.** « Relier un téléphone » inscrit le PC sur le relais du projet s'il n'en a pas, puis affiche le QR code. Rien n'est inscrit avant ce clic.

**Synchronisation.** Relier un téléphone lance `scriptor sync --background`, détaché de la fenêtre. Avec l'AppImage, une entrée dans `~/.config/autostart` le relance à l'ouverture de session. Il s'arrête avec le dernier appareil retiré ou à la désinstallation, et passe à la nouvelle version après une mise à jour.

## Considered Options

- Embarquer le Modèle dans l'AppImage : rejeté, voir l'ADR 0014. Le fichier passerait à 1,2 Go, à reprendre à chaque mise à jour.
- Faire attendre le Modèle aux captures : rejeté, car la Fiche d'une vidéo n'arriverait qu'à la fin du téléchargement.
- Relancer l'Envoi en entier : rejeté, car il téléchargerait de nouveau la vidéo chez Instagram et remonterait en tête des Envois.
- Un service utilisateur systemd pour la synchronisation : rejeté, car toutes les distributions n'ont pas systemd. Tous les bureaux courants lisent `autostart`. Un gestionnaire de fenêtres seul, comme Sway, ne le lit pas : la synchronisation y reprend quand la fenêtre s'ouvre.

## Consequences

Autoriser le fichier à s'exécuter reste à faire à la main : Linux le demande pour tout programme téléchargé, et une AppImage ne peut pas l'éviter.

Seules les publications sociales sont transcrites après coup, comme pour `capture reextract`. Une vidéo capturée depuis un fichier local avant l'arrivée du Modèle garde sa Fiche sans paroles.

Fichiers posés sur le PC : `~/.local/bin/scriptor`, `~/.local/share/applications/dev.niddam.scriptor.desktop`, l'icône du même nom, et `~/.config/autostart/dev.niddam.scriptor.sync.desktop` dès qu'un téléphone est relié. `scriptor --uninstall` les retire.

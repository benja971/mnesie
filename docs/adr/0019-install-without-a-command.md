# Tout marche après un double clic

## Status

accepted

Sur un PC, ouvrir l'AppImage suffit. Aucune des commandes d'avant (`--install`, `--download-model`, `relay join`, `device pair`, `sync`) n'est plus nécessaire. Elles restent, pour Nix et pour qui préfère un terminal.

**Installation.** Lancée sans argument, l'AppImage se copie dans `~/.local/bin`, avec son entrée de lanceur, puis ouvre la fenêtre. Une version plus récente remplace l'installée, jamais l'inverse : l'entrée de lanceur note la version. Si une commande `mnesie` d'une autre origine existe, comme un paquet Nix, rien n'est installé.

**Modèle de transcription.** `mnesie serve` et `mnesie sync` le téléchargent en arrière-plan s'il manque, et l'app montre l'avancement. Un échec est retenté après une minute, là où il s'était arrêté. `curl` hérite du verrou du téléchargement : il peut finir après la fermeture de la fenêtre sans qu'un second écrive dans le même fichier. Une configuration qui nomme un autre Modèle n'est pas concernée.

**Vidéos reçues avant le Modèle.** Leur Fiche sort tout de suite, sans les paroles, et leur Capability `transcription` porte le code `transcription_model_missing`. Quand le Modèle arrive, `capture reextract` en fait une nouvelle Capture depuis les médias conservés, puis les Fiches sont refaites par les mêmes Providers qu'au partage. Une vidéo à la fois, après les nouveaux Envois.

**Appareils.** « Relier un appareil » inscrit le PC sur le relais du projet s'il n'en a pas, puis affiche le QR code. Rien n'est inscrit avant ce clic. L'appareil photo du téléphone suffit : le code est un lien vers l'app web, qu'Android confie à l'app installée. L'app demande toujours une confirmation avant de se relier, car n'importe quelle page peut contenir un tel lien. La clé est dans le fragment du lien, que le navigateur n'envoie pas au relais.

**Synchronisation.** Relier un appareil lance `mnesie sync --background`, détaché de la fenêtre. Avec l'AppImage, une entrée dans `~/.config/autostart` le relance à l'ouverture de session. Il s'arrête avec le dernier appareil retiré ou à la désinstallation, et passe à la nouvelle version après une mise à jour. Une bibliothèque restaurée sur un autre PC arrive sans cette entrée : l'app l'y pose à sa première ouverture. Elle note dans `~/.local/state/mnesie/sync-autostart` que ce PC en a déjà eu une, pour ne pas remettre une entrée retirée exprès. Le repère part avec le dernier appareil et à la désinstallation. Limite : une entrée retirée avant la version qui pose ce repère revient une fois.

**Fenêtre.** Dans les Paramètres, « Ouvrir Mnésie au démarrage du PC » pose une seconde entrée dans `autostart`, qui ouvre la fenêtre. C'est un choix, éteint au départ. Il marche aussi avec Nix, où le service reste à la charge de l'utilisateur. Le fichier est la seule trace de ce choix : une entrée coupée depuis les réglages du bureau se voit aussi dans l'app. Il ne s'affiche pas si la fenêtre n'est pas installée.

## Considered Options

- Embarquer le Modèle dans l'AppImage : rejeté, voir l'ADR 0014. Le fichier passerait à 1,2 Go, à reprendre à chaque mise à jour.
- Faire attendre le Modèle aux captures : rejeté, car la Fiche d'une vidéo n'arriverait qu'à la fin du téléchargement.
- Relancer l'Envoi en entier : rejeté, car il téléchargerait de nouveau la vidéo chez Instagram et remonterait en tête des Envois.
- Un service utilisateur systemd pour la synchronisation : rejeté, car toutes les distributions n'ont pas systemd. Tous les bureaux courants lisent `autostart`. Un gestionnaire de fenêtres seul, comme Sway, ne le lit pas : la synchronisation y reprend quand la fenêtre s'ouvre.

## Consequences

Autoriser le fichier à s'exécuter reste à faire à la main : Linux le demande pour tout programme téléchargé, et une AppImage ne peut pas l'éviter.

Seules les publications sociales sont transcrites après coup, comme pour `capture reextract`. Une vidéo capturée depuis un fichier local avant l'arrivée du Modèle garde sa Fiche sans paroles.

Fichiers posés sur le PC : `~/.local/bin/mnesie`, `~/.local/share/applications/dev.niddam.mnesie.desktop`, l'icône du même nom, et `~/.config/autostart/dev.niddam.mnesie.sync.desktop` dès qu'un téléphone est relié, et `~/.config/autostart/dev.niddam.mnesie.desktop` si la fenêtre s'ouvre avec la session. `mnesie --uninstall` les retire, avec `~/.local/state/mnesie/sync-autostart`.

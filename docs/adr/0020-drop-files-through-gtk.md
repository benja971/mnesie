# Recevoir les fichiers déposés par GTK, et les confier par un dossier privé

## Status

accepted

Un fichier déposé dans la fenêtre du PC est reçu par GTK (`apps/desktop/src/files.rs`), pas par la page. WebKitGTK 2.52 annonce le dépôt à la page mais ne lui donne aucun fichier ([bug 323277](https://bugs.webkit.org/show_bug.cgi?id=323277)). GTK donne en plus les noms pendant le glissement.

La page garde l'interface : elle reçoit l'événement `mnesie-files` (`over`, `leave`, `drop`), montre le dépôt et rend le rang des fichiers à garder. La fenêtre copie ceux-là dans `~/.local/share/mnesie/drops/<identifiant>/<rang>/` et ne rend que l'identifiant. La page le donne à `POST /api/drops`, qui vérifie chaque fichier, reconnaît à son empreinte celui qui a déjà son Entrée, et confie les autres à un seul `knowledge batch`.

## Considered Options

- Donner les chemins à `mnesie serve` : rejeté. Il n'écoute que sur ce PC, mais un autre compte du même PC pourrait lui faire lire un fichier de son choix. Seul le propriétaire du dossier `drops` peut y poser un fichier.
- Envoyer le contenu par la page : rejeté, car la page n'a pas les fichiers, et 50 Mo passeraient deux fois en mémoire.
- Attendre la correction de WebKitGTK : rejeté, car elle n'est pas fusionnée.

## Consequences

Comme un fichier partagé du téléphone, un fichier déposé reste confié au Provider local : son texte ne part jamais vers le modèle distant. Les types et la limite de 50 Mo sont les mêmes, dans `apps/mnesie/src/agent/shared_file.rs`. Depuis l'ADR 0033, ce texte part si la personne l'a permis.

Une copie s'efface au démarrage du service, une fois ses Captures finies. L'app ouverte dans un navigateur ne reçoit pas de fichiers.

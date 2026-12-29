# Autoriser un modèle distant par une Policy dédiée

## Status

accepted

Le Provider intégré `scriptor-remote-derive` décrit une Capture avec un modèle distant qui lit les images. Il exige la Policy `remote-derive@1`, seule à laisser sortir le contenu d'une Capture. `safe-local@1` et `safe-web@1` gardent leur sens et refusent ce Provider. L'adresse de l'API, le modèle et le fichier de clé viennent de la section `[remote_derive]` de `config.toml`. Sans cette section, aucun envoi n'est possible.

## Considered Options

- Autoriser les appels distants dans `safe-local@1` : rejeté, car une Policy déjà publiée changerait de sens.
- Laisser l'utilisateur installer un Provider externe dans le `PATH` : rejeté, car la Policy ne distinguerait plus un Provider local d'un Provider distant.

## Consequences

Le Provider reçoit la caption, la transcription et au plus 16 images : au moins une par média tant que cette limite le permet, puis des instants réguliers de chaque vidéo, début et fin compris. Les images non transmises sont `unusable` dans la Couverture, avec le motif `remote-image-budget-exceeded`. Les métadonnées et la vidéo brute ne partent jamais. Le Dérivé conserve le prompt rendu dans `prompt.txt`, comme le demande l'ADR-0003. La clé passe à `curl` par son entrée standard : elle n'apparaît ni dans ses arguments, ni dans un fichier, ni dans une erreur.

Le texte du modèle est une Interprétation fondée sur les Déclarations de la Source, et la description des images est une Observation. Le modèle peut se tromper : les textes d'origine restent donc publiés à côté, comme Déclarations attribuées.

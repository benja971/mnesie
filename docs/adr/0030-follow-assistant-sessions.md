# Connecter un Agent depuis l'app, et suivre ses sessions

## Status

proposed

Un Agent lit et écrit dans la bibliothèque sans que l'utilisateur le voie. L'app le connecte donc d'un geste, et montre ce que chaque session a cherché, lu, modifié et ajouté.

- **Le serveur MCP tient le journal.** Un processus `mnesie mcp` est une session : il écrit seul son fichier, dans `sessions/`. Un verrou tenu jusqu'à sa fin dit qu'elle est en cours, même si le processus est tué. Un journal en panne n'empêche jamais un outil de répondre.
- **Une session vide disparaît.** Un client lance aussi le serveur pour vérifier qu'il répond. Cent sessions finies restent sur le PC, avec le nom du dossier de travail et non son chemin.
- **La commande de l'Agent change sa configuration.** Mnésie lit `.claude.json` et `config.toml` pour connaître l'état, mais passe par `claude mcp` et `codex mcp` pour écrire. Le format de ces fichiers leur appartient.
- **Un écran à part.** Une session est une activité, pas un réglage : sur PC et sur le web, elle a son entrée dans la colonne de gauche. Sur un téléphone, où rien ne se règle, elle est dans la page Assistants.

## Considered Options

- La liste dans la page Assistants du PC : rejetée, il fallait ouvrir les Paramètres pour suivre une session.
- Un volet à droite des fiches : rejeté, il rend la liste des fiches trop étroite.
- Un numéro de processus pour savoir si une session tourne : rejeté, le système le redonne à un autre.

## Consequences

Déconnecter un Agent ne coupe pas une session déjà ouverte : elle garde son serveur jusqu'à sa fermeture.

Les téléphones reçoivent les sessions, chiffrées comme les fiches, au plus une fois par minute. Ils n'en gardent que les trente dernières. Une session ouverte est redite toutes les demi-heures. Un PC éteint n'annonce rien : sans nouvelles depuis une heure, le téléphone ne dit plus une session en cours.

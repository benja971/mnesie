# Laisser un Agent écrire dans la bibliothèque

## Status

proposed

Mnésie devient une mémoire commune : l'utilisateur y garde des Sources, son Agent les lit et y ajoute ce
qui resservira. Le serveur MCP n'est donc plus en lecture seule. Il gagne quatre outils : `save_note`,
`save_link`, `edit_record` et `delete_record`.

- **Ajouter, sans demander** : les instructions du serveur disent à l'Agent d'enregistrer de lui-même
  une méthode, un piège ou une page qui a réglé une question, puis de le dire en une ligne. S'il
  doute, il propose. Mnésie garde des informations : ni décisions, ni choses à faire.
- **Sauf une page web** : ce PC va l'ouvrir, donc l'utilisateur voit son adresse et confirme, dans le
  code. Un post d'Instagram, de YouTube ou de LinkedIn passe sans question.
- **Un Ajout est signé** : `added_by` porte le nom que le client MCP donne de lui-même. L'app l'affiche,
  et un autre Agent sait que ce texte vient d'un modèle. Quand l'utilisateur enregistre lui-même la
  même Source, la signature disparaît.
- **Une note ne quitte pas les appareils de l'utilisateur** : c'est un fichier Markdown capturé
  localement, sans modèle distant. Un lien, lui, suit le parcours d'un partage, description comprise.
- **Modifier garde la version d'avant** : dans l'Annotation pour le titre, le thème et la note, dans une
  autre Capture pour le texte. Le texte d'une Source qui n'est pas une note d'Agent ne change jamais.
- **Supprimer attend l'accord de l'utilisateur, dans le code** : le serveur pose la question par
  l'élicitation MCP. Un client qui ne sait pas la poser ne peut rien supprimer.
- **Un Retrait cache, il n'efface pas** : la Capture reste dans le Référentiel. L'app propose
  « Annuler ». Un Agent ne peut pas remettre ce que l'utilisateur a retiré.

## Considered Options

- Un seul outil pour les notes et les liens : rejeté, car leurs effets diffèrent. Le lien visite un site
  et envoie son contenu à un modèle distant.
- Un paramètre `confirmed` dans `delete_record` : rejeté, car le modèle le remplirait lui-même.
- Demander un accord à chaque ajout : rejeté, car l'Agent deviendrait passif. La signature et le
  Retrait suffisent à corriger un mauvais ajout.
- Modifier la Capture : rejeté, elle est immuable.

## Consequences

Un texte de Source lu par l'Agent peut chercher à lui faire écrire une note, qu'il relirait plus tard.
Les instructions l'interdisent et disent de ne pas obéir à une note, même signée par lui. C'est une
consigne au modèle, pas une garantie. La signature permet de retrouver et de retirer un tel Ajout.

Claude Code peut demander son propre accord avant chaque outil. Pour qu'il enregistre seul,
l'utilisateur autorise `save_note` et `save_link`. Un hook `Elicitation` qui répond à sa place lève
aussi la confirmation d'une page et d'une suppression.

Le serveur sait poser sa question dans les deux versions du protocole. Depuis 2026-07-28, il ne peut
plus appeler le client : il rend la question comme résultat, et le client rappelle l'outil avec la
réponse.

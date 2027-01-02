# Recevoir les fiches app fermée par les tâches d'Android

## Status

accepted

L'app du téléphone ne recevait rien hors de l'écran. Entre le 30 décembre 2026 et le 1er janvier 2027, la fiche était prête sur le PC en moins de 5 minutes pour 18 partages sur 19, et sur le téléphone pour un seul.

Un partage part toujours du téléphone : il sait donc quand une fiche va arriver. Deux tâches de `JobScheduler` suffisent, dans `apps/android/src/dev/niddam/mnesie/InboxJob.java` :

- **Après un partage**, quand l'app quitte l'écran, une tâche prioritaire (`setExpedited`) écoute le relais jusqu'à la fiche. Elle s'arrête après 2 minutes si aucun PC ne prend le partage, et après 10 minutes dans tous les cas.
- **Toutes les 30 minutes**, une requête demande si quelque chose attend : la fiche d'un partage fait PC éteint, ou un ajout fait sur le PC. En veille, Android regroupe ces vérifications et les espace.

La tâche ouvre `packages/interface/background.html` dans un composant web sans écran. Seule l'app web a la clé, et ce code applique déjà les messages : il n'y a pas de second déchiffrement en Java.

## Considered Options

- Une notification push de Google (FCM) : la plus économe et la plus rapide, mais Google apprendrait quand une fiche arrive. C'est un nouveau destinataire, à décider par l'utilisateur.
- Un service permanent connecté au relais, comme ntfy : réception immédiate de tout. Mais il impose une notification permanente et une connexion ouverte jour et nuit, pour un besoin de quelques minutes par partage.
- UnifiedPush avec un serveur ntfy : même coût, plus une app à installer et un service à tenir.
- La vérification régulière seule : Android impose 15 minutes au moins entre deux, donc jamais moins de 5 minutes de façon fiable.
- Un transfert lancé par la personne (`setUserInitiated`) : sans limite de durée, mais il demande Android 14 et une notification à chaque partage. À reprendre si le temps accordé aux tâches prioritaires ne suffit pas.

## Consequences

Android accorde 30 minutes de tâche prioritaire par 24 heures à une app utilisée souvent. Au-delà, la tâche continue avec les limites ordinaires, et peut attendre la sortie de veille.

Une fiche faite plus de 10 minutes après son partage, ou un ajout fait sur le PC, arrive à la vérification suivante : environ 30 minutes, parfois des heures sur un téléphone immobile.

Samsung endort une app inutilisée depuis plusieurs jours. Elle se rattrape à l'ouverture, et rien n'est perdu.

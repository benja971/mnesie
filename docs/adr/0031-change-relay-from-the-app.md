# Changer de relais depuis l'app

## Status

accepted

Le relais a sa page dans les Paramètres, et se change à tout moment, même avec des appareils reliés ou un relais réglé dans config.toml.

- **Le nouveau d'abord.** Ce PC s'inscrit sur le nouveau relais avant de quitter l'ancien. Un refus ou un mauvais code ne change rien.
- **L'ancien est vidé, puis effacé.** Le PC reçoit ce qui l'attend, change, puis demande l'effacement. Si des partages n'ont pas pu être reçus, rien ne change et l'app demande de réessayer. Un ancien relais en panne ne retient personne : l'app dit qu'il garde encore des messages.
- **Le choix fait dans l'app passe avant config.toml.** Le fichier appartient à la personne, et peut être en lecture seule avec Nix : Mnésie ne l'écrit pas. Son relais reste proposé dans la page. En le quittant, seuls les appareils y sont retirés, pour qu'il puisse resservir.
- **La synchronisation suit.** Elle relit son relais à chaque tour : rien n'est à relancer.

## Considered Options

- Garder les appareils reliés en changeant de relais : rejeté. Un appareil ne parle qu'au relais de son QR code, et l'app web est servie par lui. Le prévenir par l'ancien relais laisserait de côté un appareil éteint.
- Bloquer le changement quand config.toml donne un relais : rejeté, la personne veut pouvoir changer à tout moment.

## Consequences

Chaque appareil est à relier de nouveau. Un partage resté dans un appareil hors ligne est perdu : la page demande de l'ouvrir avant.

Le code d'inscription est gardé sur ce PC, lisible par son seul propriétaire. Il sert à s'inscrire de nouveau quand un relais oublie un PC sans appareil.

# Un relais pour plusieurs personnes

## Status

accepted

Un relais sert plusieurs PC. Chacun s'y inscrit seul, avec un jeton qu'il tire lui-même, et reçoit un Compte. Toute requête agit dans le Compte de son jeton : aucune route ne prend un Compte en paramètre, et chaque table a le Compte dans sa clé.

Qui installe Scriptor peut héberger son relais ou utiliser celui du projet. Le même binaire fait les deux : seul `SCRIPTOR_RELAY_SIGNUP` change.

## Considered Options

- Un relais par personne : rejeté comme seul choix. Relier un téléphone demanderait un serveur à tout le monde.
- Des comptes avec adresse mail et mot de passe : rejeté. Le relais n'a pas besoin de savoir qui se sert de lui, et garderait des données personnelles de plus.
- Un proxy qui limite le débit à la place du relais : insuffisant. Il ne connaît ni les Comptes ni la place qu'ils prennent.
- PostgreSQL : rejeté. Un seul fichier SQLite suffit au volume permis, et s'héberge sans autre service.

## Consequences

Les limites vivent dans la mémoire du relais. Un redémarrage les remet à zéro, et deux relais ne partagent pas la même base.

Sans adresse mail, un PC perdu ne peut pas prouver que son Compte est le sien. Ses données s'effacent alors à leur échéance.

Le propriétaire passe avant les invités : pas de limite de débit, une place à lui, pas d'effacement automatique. Qui remplit la part des invités bloque les autres invités, pas lui.

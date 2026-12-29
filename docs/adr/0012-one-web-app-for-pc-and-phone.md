# Une seule app web pour le PC et le téléphone

## Status

accepted

Le dossier `app/` contient une app web sans étape de compilation. Sur le PC, `scriptor serve` la sert avec une API HTTP locale. Sur Android, elle vit dans un APK, ou s'installe depuis le relais avec Chrome. Elle reçoit les partages et garde une copie des Entrées dans IndexedDB. Seule la source de données change : `laptop.js` lit l'API, `phone.js` lit la copie.

L'adresse du relais sert aussi de site : la largeur de l'écran choisit la mise en page, et chaque navigateur se connecte une fois, comme un téléphone, avec sa propre clé.

## Considered Options

- Des écrans natifs sur Android et sur le PC : rejeté, car il faudrait écrire et publier trois fois les mêmes écrans.
- Seulement une app web installée depuis le navigateur : insuffisant. Chrome la rend visible dans le menu de partage d'Android, mais Brave ne crée qu'un raccourci. `android/` met donc les mêmes fichiers dans un APK, qui reçoit les partages et envoie les messages en attente.
- Tauri : rejeté pour la même raison côté Android. Sur le PC, une fenêtre affiche les mêmes fichiers : voir l'[ADR 0013](0013-native-window-on-the-pc.md).
- Chercher sur le PC par la CLI : rejeté, car le téléphone doit chercher sans le PC, et les deux doivent donner le même classement.

## Consequences

La recherche de l'ADR 0009 existe deux fois, en Rust et en JavaScript. `app/test/app.test.mjs` compare les deux classements sur des Sources tirées au hasard : une modification de l'une sans l'autre échoue en CI. L'app cherche aussi dans les notes, que la CLI ignore.

`scriptor serve` écoute sur `127.0.0.1`. Il refuse un `Host` inconnu et, pour toute écriture, une autre origine : une page web ouverte dans le navigateur ne peut donc pas l'utiliser. Un autre programme du même ordinateur le peut, comme il peut déjà lire les fichiers.

Les vidéos restent sur le PC. Le téléphone et le site ouvrent l'original sur Instagram.

La copie d'un téléphone ou d'un navigateur n'est protégée que par le verrouillage de l'appareil. Il peut l'effacer si la place manque ; le PC la renvoie alors sur demande.

Ouverte dans un navigateur, la sûreté de l'app dépend du serveur qui livre son code, comme le dit le README du relais. L'APK embarque ce code et n'a pas cette limite. En échange, un changement d'écran demande d'installer un nouvel APK.

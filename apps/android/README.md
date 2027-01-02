# App Android

Les écrans de `packages/interface/`, dans une app Android. Elle n'utilise aucun navigateur installé, seulement
le composant web d'Android. Elle ajoute ce qu'une page ne peut pas faire dans tous les
navigateurs :

- Mnésie apparaît dans le menu « Partager » d'Android, pour un lien, un texte, un PDF ou un
  fichier Markdown de 50 Mo au plus.
- Un partage est écrit sur le téléphone avant l'ouverture de l'app, puis chiffré.
- Android dépose les messages en attente dès que le réseau revient, même app fermée.
- Après un partage, Android reçoit la fiche app fermée et écran éteint, sans notification ni
  service de Google. Il vérifie aussi toutes les 30 minutes environ si autre chose attend : voir
  l'[ADR 0025](../../docs/adr/0025-receive-with-the-app-closed.md).
- Le code de l'app vient de l'APK. Le relais ne peut pas le remplacer.

Elle demande Android 13 ou plus récent. Les sources Java n'ont aucune dépendance.

## Construire

Il faut un JDK 17 et le SDK Android, avec `platforms;android-36` et `build-tools;36.0.0` :

```bash
apps/android/build.sh mnesie-unsigned.apk
```

La CI construit aussi cet APK (artefact `mnesie-android`) et l'essaie dans un émulateur avec
`packages/interface/test/android-device.mjs`.

## Signer

Android n'accepte une mise à jour que si elle porte la même signature. La clé reste donc hors du
dépôt, et mérite une sauvegarde. À faire une seule fois :

```bash
bash -c 'umask 077; mkdir -p ~/.config/mnesie && head -c 32 /dev/urandom | base64 > ~/.config/mnesie/android.pass'
nix shell nixpkgs#jdk17_headless -c keytool -genkeypair -alias mnesie -keyalg EC -groupname secp256r1 \
  -validity 10000 -dname CN=Mnesie -storetype PKCS12 \
  -keystore ~/.config/mnesie/android.p12 -storepass:file ~/.config/mnesie/android.pass
```

Puis, pour chaque version :

```bash
nix shell nixpkgs#apksigner -c apps/android/sign.sh ~/.config/mnesie/android.p12 \
  ~/.config/mnesie/android.pass mnesie-unsigned.apk mnesie.apk
```

À chaque version, la CI signe elle-même l'APK. Elle lit la clé dans deux secrets de
l'environnement GitHub `release`, que seuls les tags `v*` peuvent utiliser. À faire une fois,
depuis le PC qui a la clé :

```bash
gh api -X PUT repos/benja971/mnesie/environments/release \
  -F 'deployment_branch_policy[protected_branches]=false' \
  -F 'deployment_branch_policy[custom_branch_policies]=true'
gh api -X POST repos/benja971/mnesie/environments/release/deployment-branch-policies \
  -f name='v*' -f type=tag
base64 -w0 ~/.config/mnesie/android.p12 | gh secret set ANDROID_KEYSTORE_BASE64 --env release -R benja971/mnesie
gh secret set ANDROID_KEYSTORE_PASSWORD --env release -R benja971/mnesie < ~/.config/mnesie/android.pass
```

Sans ces secrets, la version sort sans APK.

## Installer

1. Sur le téléphone, ouvrir `https://<relais>/mnesie.apk`, puis autoriser le navigateur à
   installer des apps.
2. Sur le PC, « Relier un appareil » dans l'app, ou `mnesie device pair <nom>`. Un nom déjà pris se libère avec
   `mnesie device revoke <nom>`.
3. Viser le QR code avec l'appareil photo, puis accepter dans l'app. « Scanner le QR code », dans
   l'app, marche aussi.

Android ouvre l'app sans passer par le navigateur pour le relais du projet seulement : il vérifie
`packages/interface/.well-known/assetlinks.json`, qui contient l'empreinte du certificat de l'APK. Pour un autre
relais, la page ouverte propose « Ouvrir dans l'app ».

Une mise à jour s'installe par-dessus la précédente : l'appairage et les fiches restent.

## Mesurer la réception app fermée

À faire sur un vrai téléphone, PC allumé, sur deux ou trois jours d'usage normal et sans rouvrir
Mnésie après un partage.

- **Délai** : sur le relais, le temps entre l'arrivée d'un partage et l'effacement de la fiche
  décrite, une fois lue par le téléphone. But : moins de 5 minutes pour 9 partages sur 10.
- **Batterie** : Réglages > Batterie donne la part de Mnésie. But : moins de 2 % par jour.
- **Détail**, téléphone branché en débogage USB, avant de le recharger complètement :

```bash
adb shell dumpsys batterystats --charged dev.niddam.mnesie | grep -iE 'estimated|InboxJob|OutboxJob|mobile|wifi'
adb shell dumpsys jobscheduler dev.niddam.mnesie | grep -E 'JOB #|START|STOP|Ready:'
adb shell am get-standby-bucket dev.niddam.mnesie
```

Pour arrêter tout de suite, sans rien réinstaller : Réglages > Applications > Mnésie > Batterie >
« Restreinte ». L'app n'envoie et ne reçoit alors plus qu'ouverte. Pour revenir en arrière, annuler
la fusion, puis construire, signer et installer un nouvel APK : Android refuse une version plus
ancienne. L'appairage et les fiches restent.

# App Android

Les écrans de `app/`, dans une app Android. Elle n'utilise aucun navigateur installé, seulement
le composant web d'Android. Elle ajoute ce qu'une page ne peut pas faire dans tous les
navigateurs :

- Scriptor apparaît dans le menu « Partager » d'Android, pour un lien, un texte, un PDF ou un
  fichier Markdown de 50 Mo au plus.
- Un partage est écrit sur le téléphone avant l'ouverture de l'app, puis chiffré.
- Android dépose les messages en attente dès que le réseau revient, même app fermée.
- Le code de l'app vient de l'APK. Le relais ne peut pas le remplacer.

Elle demande Android 13 ou plus récent. Les sources Java n'ont aucune dépendance.

## Construire

Il faut un JDK 17 et le SDK Android, avec `platforms;android-36` et `build-tools;36.0.0` :

```bash
android/build.sh scriptor-unsigned.apk
```

La CI construit aussi cet APK (artefact `scriptor-android`) et l'essaie dans un émulateur avec
`app/test/android-device.mjs`.

## Signer

Android n'accepte une mise à jour que si elle porte la même signature. La clé reste donc sur le
laptop, hors du dépôt, et mérite une sauvegarde. À faire une seule fois :

```bash
bash -c 'umask 077; mkdir -p ~/.config/scriptor && head -c 32 /dev/urandom | base64 > ~/.config/scriptor/android.pass'
nix shell nixpkgs#jdk17_headless -c keytool -genkeypair -alias scriptor -keyalg EC -groupname secp256r1 \
  -validity 10000 -dname CN=Scriptor -storetype PKCS12 \
  -keystore ~/.config/scriptor/android.p12 -storepass:file ~/.config/scriptor/android.pass
```

Puis, pour chaque version :

```bash
nix shell nixpkgs#apksigner -c apksigner sign --ks ~/.config/scriptor/android.p12 \
  --ks-pass file:$HOME/.config/scriptor/android.pass --out scriptor.apk scriptor-unsigned.apk
nix shell nixpkgs#apksigner -c apksigner verify --print-certs scriptor.apk
```

## Installer

1. Sur le téléphone, ouvrir `https://<relais>/scriptor.apk`, puis autoriser le navigateur à
   installer des apps.
2. Sur le PC, `scriptor device pair <nom>`. Un nom déjà pris se libère avec
   `scriptor device revoke <nom>`.
3. Dans l'app, « Scanner le QR code ».

Une mise à jour s'installe par-dessus la précédente : l'appairage et les fiches restent.

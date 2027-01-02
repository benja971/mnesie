# Relier un téléphone, une tablette ou un navigateur

L'[app Android](../../apps/android/README.md) reçoit les partages et garde une copie des fiches, reçue par
un relais chiffré : voir l'[ADR 0012](../adr/0012-one-web-app-for-pc-and-phone.md). Sur le PC,
clique sur « Relier un appareil », puis vise le QR code avec l'appareil photo du téléphone ou de la
tablette : Mnésie s'y ouvre et se relie. Sans l'app, la page ouverte propose de l'installer. Avec l'AppImage, la
synchronisation continue ensuite fenêtre fermée, et reprend à chaque ouverture de session.

Sans l'app, ou avec Nix, où un service utilisateur doit garder `mnesie sync` actif :

```bash
mnesie relay join                # ou : mnesie relay join <ton relais> --code <code>
mnesie sync                      # à laisser tourner
mnesie device pair telephone     # affiche le QR code à scanner
```

Le relais transmet des messages chiffrés qu'il ne peut pas lire. Tu peux
[héberger le tien](../../apps/relay/host/README.md). `mnesie relay leave` y efface tout.

La page **Relais** des Paramètres montre celui de ce PC et permet d'en changer à tout moment. Chaque
appareil est alors à relier de nouveau, et les fiches restent sur le PC.

La page **Appareils** donne le nom, le type et la dernière visite de chacun. Le crayon change le nom.

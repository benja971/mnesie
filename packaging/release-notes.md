## Scriptor devient Mnésie

- **PC** : ferme Scriptor, y compris `scriptor sync`, puis ouvre la nouvelle AppImage. Ta bibliothèque et tes réglages sont repris au premier lancement, et l'ancienne app est retirée. La commande est maintenant `mnesie`.
- **Android** : Mnésie est une nouvelle app. Attends que tes envois soient partis de Scriptor, installe Mnésie, relie-la au PC, puis désinstalle Scriptor.
- **Claude Code** : le serveur MCP se lance avec `mnesie mcp`.
- **Relais chez toi** : l'image est `ghcr.io/benja971/mnesie-relay`, et ses variables commencent par `MNESIE_RELAY_`.

## Installer

- **PC Linux x86-64** : télécharge `mnesie-x86_64.AppImage`, autorise-le à s'exécuter dans ses propriétés, puis ouvre-le d'un double clic. Il s'ajoute à tes applications et télécharge tout seul de quoi transcrire les vidéos (669 Mo). La même chose met à jour une version précédente.
- **Android 13 ou plus récent** : sur le PC, clique sur « Relier un appareil », puis vise le QR code avec l'appareil photo. La page propose d'installer l'app, qui est aussi ci-dessous (`mnesie.apk`).

Relier un appareil passe par un relais : celui du projet, quand il accepte de nouveaux PC. Tu peux aussi [héberger le tien](https://github.com/benja971/mnesie/blob/main/apps/relay/host/README.md).


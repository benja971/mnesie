## Scriptor devient Mnésie

- **PC** : ferme Scriptor, puis lance `--install` avec la nouvelle AppImage. Ta bibliothèque et tes réglages sont repris au premier lancement, et l'ancienne app est retirée. La commande est maintenant `mnesie`.
- **Android** : Mnésie est une nouvelle app. Attends que tes envois soient partis de Scriptor, installe Mnésie, relie-la au PC, puis désinstalle Scriptor.
- **Claude Code** : le serveur MCP se lance avec `mnesie mcp`.
- **Relais chez toi** : l'image est `ghcr.io/benja971/mnesie-relay`, et ses variables commencent par `MNESIE_RELAY_`.

## Installer

- **PC Linux x86-64** : télécharge `mnesie-x86_64.AppImage`, puis lance `chmod +x mnesie-x86_64.AppImage` et `./mnesie-x86_64.AppImage --install`. Pour transcrire les vidéos, ajoute le Modèle avec `mnesie --download-model` (669 Mo).
- **Android 13 ou plus récent** : installe `mnesie.apk`, puis relie le téléphone au PC avec un QR code.

Relier un téléphone passe par un relais : `mnesie relay join` s'inscrit sur celui du projet quand il accepte de nouveaux PC. Tu peux aussi [héberger le tien](https://github.com/benja971/mnesie/blob/main/relay/host/README.md).


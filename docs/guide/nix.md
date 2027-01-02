# Installer avec Nix

L'[AppImage](../../README.md#installer) suffit sur la plupart des distributions. Cette page est pour
qui préfère un paquet Nix.

Le paquet embarque le binaire et ses Providers externes (`ffmpeg`,
`parakeet-cli`, `yt-dlp`, `tesseract`, `poppler-utils`, `curl`, rendu Web) :

```bash
nix build github:benja971/mnesie -o ~/.local/share/mnesie/package
ln -s ~/.local/share/mnesie/package/bin/mnesie ~/.local/bin/mnesie
```

Le lien `package` protège le paquet du ramasse-miettes de Nix.

## La fenêtre

`mnesie-desktop` est un second paquet. Il attend `mnesie serve`, qui doit tourner à côté :

```bash
nix build github:benja971/mnesie#desktop -o ~/.local/share/mnesie/desktop
ln -s ~/.local/share/mnesie/desktop/bin/mnesie-desktop ~/.local/bin/mnesie-desktop
ln -s ~/.local/share/mnesie/desktop/share/applications/dev.niddam.mnesie.desktop ~/.local/share/applications/
ln -s ~/.local/share/mnesie/desktop/share/icons/hicolor/scalable/apps/dev.niddam.mnesie.svg ~/.local/share/icons/hicolor/scalable/apps/
```

Pour que le téléphone reste à jour, un service utilisateur doit garder `mnesie sync` actif : voir
[Relier un appareil](relier-un-appareil.md).

# Contribuer

Une question ou un bug : ouvre une [issue](https://github.com/benja971/mnesie/issues/new/choose). Pour
un changement important, parles-en d'abord dans une issue. Une faille se signale
[en privé](.github/SECURITY.md).

L'[architecture](docs/architecture.md) dit où trouver quoi. Le
[README](README.md#essayer-le-code) lance l'app avec des données inventées en cinq commandes.

## Préparer son PC

Il faut Linux x86-64. Nix n'est pas obligatoire : il sert à la CI, et à construire l'AppImage.

### Sans Nix

Essayé sur Ubuntu 24.04, avec Rust stable et Node 22 :

```bash
sudo apt install curl ffmpeg libsecret-tools poppler-utils qrencode tesseract-ocr tesseract-ocr-fra tesseract-ocr-spa
npm install --no-save playwright
npx playwright install firefox chromium
export PATH="$PWD/apps/mnesie/scripts/bin:$PATH"
```

`apps/mnesie/scripts/bin` contient les deux commandes que `mnesie` appelle pour lire le web. Ensuite,
selon ce que tu veux essayer :

- **Instagram, LinkedIn et YouTube** : un [`yt-dlp`](https://github.com/yt-dlp/yt-dlp) récent. Celui
  des distributions est souvent trop vieux.
- **Transcription** : `parakeet-cli`, à compiler depuis
  [whisper.cpp](https://github.com/ggml-org/whisper.cpp). Le modèle,
  669 Mo, vient avec `mnesie --download-model` ou à l'ouverture de l'app. Sans eux, tout le reste marche.

### Avec Nix

`nix develop`, ou `direnv allow`, fournit toutes ces versions et les outils de vérification. Ce sont
celles de la CI.

## Compiler et tester

```bash
cargo build
cargo test
cargo fmt --check
cargo clippy --all-targets -- -D warnings
```

Les tests n'ont besoin ni du modèle de transcription ni d'un compte. Ils remplacent `yt-dlp` et
`parakeet-cli` par de faux programmes. Certains cherchent l'adresse de sites publics : il leur faut un
DNS qui répond.

La CI lance aussi `cargo machete` et `cargo deny check`, fournis par `nix develop`. Un Rust plus récent
que celui de Nix peut signaler, avec clippy, des lignes que tu n'as pas touchées : seule la CI compte.

Pour essayer à la main sans toucher à ta bibliothèque, lance `mnesie` avec un autre
`XDG_DATA_HOME` et un autre `XDG_CONFIG_HOME`.

### L'app

Les fichiers de `packages/interface/` sont inclus dans `mnesie` : relance `cargo build` après un
changement.

```bash
NODE_PATH="$PWD/node_modules" node --test --test-force-exit packages/interface/test/search.test.mjs packages/interface/test/app.test.mjs
```

Avec Nix, `mnesie-app-test` lance les mêmes tests. Un nouveau fichier s'ajoute à `APP_FILES` dans
`apps/mnesie/src/agent/serve.rs`, et à `FILES` dans `sw.js` pour s'ouvrir hors ligne. L'empreinte qui
fait prendre la nouvelle version aux téléphones se calcule seule (`packages/app-version`).

Les types s'écrivent en commentaires JSDoc et se vérifient à part. Rien n'est compilé :

```bash
npx -p typescript@5.9 tsc -p packages/interface   # avec Nix : tsc -p packages/interface
```

### La fenêtre du PC

```bash
sudo apt install libgtk-4-dev libwebkitgtk-6.0-dev
cd apps/desktop && cargo build
```

Avec `mnesie serve` à côté, `apps/desktop/target/debug/mnesie-desktop` ouvre la fenêtre. Son test
pilote la vraie fenêtre et demande Nix : après `cargo build` à la racine,
`nix develop .#desktop -c mnesie-desktop-test`. Ses captures d'écran vont dans `target/desktop/`.

### Le reste

- **Relais** : `cd apps/relay && cargo test`. Voir [son README](apps/relay/README.md).
- **Android** : un JDK 17 et le SDK Android. Voir [son README](apps/android/README.md).
- **Site** : `cd apps/site && npm ci && npm run dev`. L'essai est `npm run build && npm test`, et la
  mise en ligne est dans [apps/site/host](apps/site/host/README.md).
- **AppImage** : `nix build .#appimage`, puis `packaging/appimage/test.sh result` l'essaie dans six
  distributions. Voir l'[ADR 0014](docs/adr/0014-appimage-from-the-nix-packages.md).

## Proposer un changement

1. Pars de `develop`, et ouvre ta PR vers `develop`. `main` reçoit les versions publiées.
2. Écris tes commits en français, avec un préfixe [Conventional Commits](https://www.conventionalcommits.org/fr/) :
   `feat:`, `fix:`, `docs:`, `refactor:`, `test:`, `ci:` ou `chore:`. Ils font le journal des versions.
3. Suis les [standards de code](CODING_STANDARDS.md). Les noms du code sont en anglais ; les
   commentaires, la documentation et les textes affichés sont en français.
4. Un bug corrigé arrive avec le test qui le reproduit.

Un choix qui engage la suite mérite une page dans `docs/adr/`, avec le numéro suivant.

`AGENTS.md`, `.agents/` et `.claude/` sont les consignes des agents de code. Tu peux les ignorer.

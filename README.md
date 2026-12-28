# scriptor

CLI de capture vérifiable de sources locales et web. Une capture conserve sa
preuve, ses médias, ses extractions et leur provenance dans un Référentiel
local.

## Installation

Le paquet Nix embarque le binaire et ses Providers externes (`ffmpeg`,
`whisper-cpp`, `yt-dlp`, `tesseract`, `poppler-utils`, `curl`, rendu Web) :

```bash
nix build github:benja971/scriptor -o ~/.local/share/scriptor/package
ln -s ~/.local/share/scriptor/package/bin/scriptor ~/.local/bin/scriptor
```

Le lien `package` protège le paquet du ramasse-miettes de Nix.

## Usage

```bash
scriptor capture <fichier-ou-url> --policy safe-local@1
scriptor capture <url> --policy safe-web@1
scriptor job wait <job_id>
scriptor capture inspect <capture_id>
scriptor capture search "une expression"
```

`safe-web@1` capture les pages publiques et les publications Instagram ou
LinkedIn. Pour ces publications, Scriptor récupère la caption et les médias
dans leur ordre de publication. Chaque vidéo capturée produit aussi une
transcription locale via Whisper et des keyframes via ffmpeg.

La recherche parcourt les preuves textuelles, captions et transcriptions
publiées. Elle effectue actuellement une correspondance textuelle
insensible à la casse.

`scriptor knowledge search "<mots>"` retrouve une Source d'après ses Fiches de
connaissance, un Résultat par Source. Pour qu'un modèle distant décrive aussi les
images, voir [Providers de Dérivés](docs/derive-provider.md#provider-distant).

## App

`scriptor serve` ouvre l'app sur `http://localhost:8420` : bibliothèque, recherche,
inspirations et envois. Elle n'est visible que depuis cet ordinateur. Pour la garder
dans une fenêtre à part, utilisez « Installer » dans Chrome.

Un lien Instagram collé dans Envois est capturé puis décrit, par le Provider distant
s'il est configuré, sinon par le Provider local. Les notes et les thèmes choisis sont
enregistrés à côté des Captures, dans `annotations/`, sans les modifier.

L'[app Android](android/README.md) reprend les mêmes écrans et reçoit les partages. Elle
garde une copie des fiches, reçue par un relais chiffré : voir
[ADR 0012](docs/adr/0012-one-web-app-for-pc-and-phone.md).

## Claude Code

`scriptor mcp` est un serveur MCP local, en lecture seule. Il laisse Claude Code
retrouver une Source et lire sa Fiche :

```bash
claude mcp add --scope user scriptor -- scriptor mcp
```

| Outil | Rôle |
| --- | --- |
| `search` | Recherche de connaissance, un Résultat par Source |
| `get_record` | Fiche décrite la plus récente du post : titre, thème, auteur, date, Énoncés, liste des textes |
| `read_text` | Caption, transcription ou texte à l'écran en entier |

Demandez par exemple : « retrouve le reel sur les graphiques React et dis-moi
quels outils il cite ». Le texte lu est transmis au modèle de Claude Code.

## Développement

```bash
nix develop
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo build
cargo test
scriptor-app-test
```

Le devShell fournit `ffmpeg`, `whisper-cpp`, `yt-dlp`, les outils Rust et les
providers web emballés par le projet.

`scriptor-app-test` essaie l'app dans un navigateur, sur des reels inventés. Après un
changement dans `app/`, lancez `node app/version.mjs` : les téléphones ne prennent la
nouvelle version que si cette empreinte change. Pour voir l'app avec ces reels :

```bash
node app/test/demo.mjs /tmp/demo
XDG_DATA_HOME=/tmp/demo scriptor serve
```

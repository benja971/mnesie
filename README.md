# Mnésie

**Retrouve ce que tu as voulu garder, en décrivant ce dont tu te souviens.**

[![Recherche « idée pour un dashboard plus simple » dans l'app : les reels qui en parlent, et pourquoi chacun ressort.](docs/images/recherche.webp)](https://mnesie.benjamin-niddam.dev)

Tu gardes un reel parce qu'il contient une idée utile. Trois semaines plus tard, tu te souviens de
l'idée, pas du compte ni du titre. Envoie-le à Mnésie : elle garde l'original, transcrit la vidéo,
lit le texte à l'écran et en tire une fiche. Ensuite, tu cherches avec tes mots.

- **Ce qu'elle garde** : reels et posts Instagram, vidéos et posts YouTube, posts LinkedIn, pages web, PDF,
  Markdown et texte.
- **Où on cherche** : sur le PC, sur Android même PC éteint, dans un navigateur, dans un terminal, et
  dans Claude Code par un serveur MCP.
- **Où sont les données** : sur ton PC. Le téléphone en a une copie, reçue par un relais qui ne
  transporte que des messages chiffrés.

Mnésie est un projet personnel, sous licence MIT. Elle demande un PC Linux x86-64, et son
interface est en français. [Le site](https://mnesie.benjamin-niddam.dev) la montre en mouvement.

## Installer

Commence par le PC : sans lui, le téléphone et l'app web restent vides.

### PC sous Linux

1. Télécharge [l'AppImage](https://github.com/benja971/mnesie/releases/latest/download/mnesie-x86_64.AppImage),
   un seul fichier de 544 Mo avec tous ses outils. Il ne faut rien d'autre, ni droit administrateur.
2. Autorise-la à s'exécuter : clic droit, « Propriétés », « Exécutable comme un programme ». Ou
   `chmod +x mnesie-x86_64.AppImage`.
3. Ouvre-la d'un double clic.

Mnésie s'ajoute à tes applications, et le fichier téléchargé peut être supprimé. Le modèle de
transcription, 669 Mo, se télécharge pendant que tu te sers déjà de l'app. Pour mettre à jour, ouvre
la nouvelle AppImage.

Si rien ne s'ouvre, il manque sans doute FUSE : installe le paquet `fuse3`, ou lance le fichier avec
`--appimage-extract-and-run`. L'essai automatique couvre Ubuntu 22.04, 24.04 et 26.04, Debian 12,
Fedora 43 et Arch. Alpine et les PC ARM ne sont pas essayés.

### Téléphone Android

Dans l'app du PC, clique sur « Relier un appareil », puis vise le QR code avec l'appareil photo. La
page propose d'installer [l'APK](https://github.com/benja971/mnesie/releases/latest/download/mnesie.apk),
pour Android 13 ou plus récent. Mnésie apparaît ensuite dans le menu « Partager ».

Les messages passent par le relais du projet, ou par [le tien](apps/relay/host/README.md).

### Claude Code

```bash
claude mcp add --scope user mnesie -- mnesie mcp
```

## Ce qui marche sans rien configurer

| Fonction | Sans réglage | Ce qu'il faut sinon |
| --- | --- | --- |
| Garder un contenu public ou un fichier, lire le texte à l'écran, chercher, annoter | oui | |
| Transcrire les vidéos, en [25 langues d'Europe](docs/adr/0017-parakeet-replaces-whisper.md#consequences) | oui, une fois le modèle téléchargé | |
| Chercher depuis Claude Code | oui, après la commande ci-dessus | |
| Partager depuis Android et y retrouver ses fiches | non | [Relier le téléphone](docs/guide/relier-un-appareil.md) |
| Décrire les images, donner un titre et un thème aux fiches | non | [Brancher ton IA](docs/guide/brancher-son-ia.md) : OpenAI, Anthropic, Ollama sur ton PC, ou un autre serveur |

Cette dernière ligne change beaucoup le résultat. La recherche compare des mots, pas des idées : sans
IA, elle n'a que la légende, les paroles et le texte lu. Avec une IA, chaque fiche gagne un résumé,
une description des images et des synonymes.

**Ce qui sort du PC.** Sans IA ni appareil relié : les demandes aux sites que tu captures, et le
téléchargement du modèle depuis Hugging Face. Avec une IA, son service reçoit les textes de chaque
contenu (légende, paroles, page, texte lu à l'écran) et 40 images au plus. Il reçoit aussi le texte de tes
documents, si tu le permets, et tes notes dictées, si tu demandes à les nettoyer. Claude Code reçoit les
fiches et les images qu'il lit.
[Qui voit tes données, et ce qui les protège](docs/guide/securite.md).

## Comment c'est fait

```mermaid
flowchart LR
  partage["Android<br>menu Partager"] <-->|chiffré| relais["Relais<br>ne peut rien lire"]
  relais <-->|chiffré| pc
  subgraph pc["Ton PC"]
    capture["Capture<br>original, paroles, texte à l'écran"] --> fiche["Fiche<br>locale, puis décrite"]
    fiche --> recherche["Recherche"]
  end
  fiche <-.->|facultatif| api["API qui lit les images"]
  recherche --> app["App du PC"]
  recherche --> claude["Claude Code"]
```

Le service est en Rust. L'app est en JavaScript sans framework ni étape de build, la même sur le PC,
Android et le web.

```
apps/
  mnesie/      la commande, le service et le serveur MCP
  desktop/     la fenêtre du PC
  android/     l'app Android
  relay/       le relais chiffré
  site/        le site vitrine
packages/
  interface/   les écrans, communs au PC, à Android et au web
  app-version/ l'empreinte qui leur fait prendre une nouvelle version
```

[L'architecture](docs/architecture.md) dit où trouver quoi dans le code.

## Essayer le code

Avec Rust, Node et `ffmpeg`, sans toucher à ta configuration ni rien installer de Mnésie :

```bash
git clone https://github.com/benja971/mnesie.git && cd mnesie
npm install --no-save playwright && npx playwright install chromium
cargo build
node packages/interface/test/demo.mjs /tmp/demo
XDG_DATA_HOME=/tmp/demo XDG_CONFIG_HOME=/tmp/demo/config ./target/debug/mnesie serve
```

L'app s'ouvre sur `http://localhost:8420`, avec des reels inventés.
[CONTRIBUTING.md](CONTRIBUTING.md) donne la suite : les tests, la fenêtre, l'app Android et le relais.

## Documentation

- **Se servir de Mnésie** : [l'app du PC et ses raccourcis](docs/guide/pc.md),
  [relier un appareil](docs/guide/relier-un-appareil.md),
  [tes données sur le disque](docs/guide/donnees.md), [Claude Code](docs/guide/claude-code.md),
  [la ligne de commande](docs/guide/ligne-de-commande.md), [installer avec Nix](docs/guide/nix.md).
- **Héberger** : [son relais](apps/relay/host/README.md).
- **Comprendre et modifier** : [architecture](docs/architecture.md),
  [contribuer](CONTRIBUTING.md), [toute la documentation](docs/README.md).

## Licence

[MIT](LICENSE). Les vidéos sont transcrites par
[Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3) de NVIDIA, sous licence
[CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/), dans la
[conversion de ggml-org](https://huggingface.co/ggml-org/parakeet-GGUF).

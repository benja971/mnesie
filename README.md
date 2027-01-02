# Mnésie

[![« Celui avec la courbe jaune ». Reel, page ou document : décris-le comme tu t'en souviens, Mnésie le retrouve.](site/public/partage.png)](https://mnesie.benjamin-niddam.dev)

**Retrouve tout ce que tu as voulu garder, en décrivant ce dont tu te souviens.**

Un reel, une page web, un PDF ou un document texte : envoie-le à Mnésie, elle en garde l'original
et une fiche. Plus tard, un détail suffit.

- **Sur le PC**, sous Linux : une app dans sa fenêtre, avec bibliothèque et recherche. C'est le PC
  qui capture, transcrit, lit le texte à l'écran et garde les originaux.
- **Sur Android** : les mêmes écrans, et Mnésie dans le menu « Partager ». Les fiches se
  consultent et se cherchent même quand le PC est éteint.
- **Dans un navigateur** : l'[app web](https://app-mnesie.benjamin-niddam.dev), à relier au PC comme
  un téléphone.
- **Dans Claude Code** : un serveur MCP. Claude y cherche ce que tu as gardé, et y enregistre ce qui
  te resservira.
- **Dans un terminal** : la commande `mnesie`, pour capturer, chercher et relier les appareils.

Le PC et le téléphone échangent par un relais, qui transmet des messages chiffrés sans pouvoir les
lire. [Le site](https://mnesie.benjamin-niddam.dev) montre le résultat, et
[ce que chaque machine voit](https://mnesie.benjamin-niddam.dev/fonctionnement.html).

## Installation

Commence par le PC : sans lui, le téléphone et l'app web restent vides.

### PC sous Linux : AppImage

[Télécharger la dernière version](https://github.com/benja971/mnesie/releases/latest/download/mnesie-x86_64.AppImage) :
un seul fichier de 544 Mo, pour les PC x86-64, avec la commande `mnesie`, l'app dans sa fenêtre
et les outils dont ils ont besoin. Il n'y a rien d'autre à installer, ni droit administrateur.

1. Autorise le fichier à s'exécuter : clic droit, « Propriétés », puis « Exécutable comme un
   programme ». Linux le demande pour tout programme téléchargé. En ligne de commande :
   `chmod +x mnesie-x86_64.AppImage`.
2. Ouvre-le d'un double clic.

Mnésie s'ouvre, et s'ajoute au lanceur d'applications. Le fichier téléchargé peut être supprimé.
Le Modèle de transcription, 669 Mo, se télécharge depuis Hugging Face pendant que tu te sers déjà
de l'app. Les vidéos reçues entre-temps sont transcrites dès qu'il est là. Voir
l'[ADR 0019](docs/adr/0019-install-without-a-command.md).

| Commande | Effet |
| --- | --- |
| `mnesie` | Ouvre la fenêtre. Le service local démarre et s'arrête avec elle |
| `<AppImage> --install` | Installe ou met à jour, sans ouvrir la fenêtre |
| `mnesie --uninstall` | Retire l'app, sans toucher à la bibliothèque |

Pour mettre à jour, ouvre la nouvelle AppImage d'un double clic. La commande `mnesie` est dans
`~/.local/bin`.

L'AppImage se monte avec FUSE, présent sur la plupart des bureaux Linux. Si `fusermount3`
manque, installe le paquet `fuse3`, ou lance le fichier avec `--appimage-extract-and-run`.

L'essai automatique couvre Ubuntu 22.04, 24.04 et 26.04, Debian 12, Fedora 43 et Arch, sur un
écran virtuel. Une carte NVIDIA avec le pilote propriétaire affiche la fenêtre sans
accélération. Alpine et les PC ARM ne sont pas essayés.

### Nix

Le paquet Nix embarque le binaire et ses Providers externes (`ffmpeg`,
`parakeet-cli`, `yt-dlp`, `tesseract`, `poppler-utils`, `curl`, rendu Web) :

```bash
nix build github:benja971/mnesie -o ~/.local/share/mnesie/package
ln -s ~/.local/share/mnesie/package/bin/mnesie ~/.local/bin/mnesie
```

Le lien `package` protège le paquet du ramasse-miettes de Nix.

### Téléphone Android

[Télécharger l'APK](https://github.com/benja971/mnesie/releases/latest/download/mnesie.apk),
pour Android 13 ou plus récent, puis [relier le téléphone au PC](#relier-un-téléphone).

### Ce qui marche sans rien configurer

| Fonction | Sans réglage | Pour aller plus loin |
| --- | --- | --- |
| Capturer un reel public, une page web, un PDF, un texte | oui | |
| Lire le texte à l'écran, chercher, annoter, interroger par le MCP | oui | |
| Transcrire les vidéos en [25 langues d'Europe](docs/adr/0017-parakeet-replaces-whisper.md#consequences) | oui, une fois le Modèle téléchargé par l'app | Sans l'app : `mnesie --download-model` |
| Décrire les images, donner un titre et un thème aux fiches | non | Une API compatible OpenAI qui lit les images : [Provider distant](docs/derive-provider.md#provider-distant) |
| Retrouver les fiches sur le téléphone, partager depuis Android | non | [« Relier un appareil »](#relier-un-appareil) dans l'app |

Sans API, la fiche reprend la caption, la transcription et le texte des documents. Rien ne
quitte alors le PC, à part les demandes aux sites capturés.

Les vidéos sont transcrites par [Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3)
de NVIDIA, sous licence [CC-BY-4.0](https://creativecommons.org/licenses/by/4.0/), dans la
[conversion de ggml-org](https://huggingface.co/ggml-org/parakeet-GGUF).

## App sur le PC

`mnesie serve` ouvre l'app sur `http://localhost:8420` : bibliothèque, en liste ou en
grille, recherche et ajout d'un lien. Elle n'est visible que depuis cet ordinateur.

`mnesie-desktop` l'affiche dans sa propre fenêtre, avec son icône et son entrée dans le
lanceur. L'AppImage le contient déjà. Avec Nix, il attend `mnesie serve`, qui doit tourner à
côté :

```bash
nix build github:benja971/mnesie#desktop -o ~/.local/share/mnesie/desktop
ln -s ~/.local/share/mnesie/desktop/bin/mnesie-desktop ~/.local/bin/mnesie-desktop
ln -s ~/.local/share/mnesie/desktop/share/applications/dev.niddam.mnesie.desktop ~/.local/share/applications/
ln -s ~/.local/share/mnesie/desktop/share/icons/hicolor/scalable/apps/dev.niddam.mnesie.svg ~/.local/share/icons/hicolor/scalable/apps/
```

Un lien vers Instagram s'ouvre dans le navigateur par défaut.

Pour ouvrir la fenêtre à chaque démarrage du PC, active « Ouvrir Mnésie au démarrage du PC » dans
les Paramètres. Le bureau doit lire `~/.config/autostart`, ce que Sway seul ne fait pas.

Dépose des PDF, du Markdown ou du texte n'importe où dans la fenêtre : ils rejoignent ta bibliothèque.

Les flèches choisissent une fiche, puis une touche agit dessus :

| Touche | Action |
| --- | --- |
| <kbd>C</kbd> | Copier la fiche pour Claude, avec ses images clés |
| <kbd>J</kbd> | Choisir les images à joindre |
| <kbd>I</kbd> | Copier l'image, ou celle que la vidéo ouverte affiche |
| <kbd>L</kbd> | Copier le lien |
| <kbd>O</kbd> | Voir l'original |
| <kbd>N</kbd> | Écrire une note |
| <kbd>X</kbd> | Choisir plusieurs fiches, pour les copier ensemble |
| <kbd>A</kbd> | Ajouter un lien, et voir ce qui est en cours ou a échoué |
| <kbd>Espace</kbd> | Voir l'image ou la vidéo en grand |
| <kbd>Échap</kbd> | Revenir en arrière |

Le clic droit et le bouton ⋯ de la fiche montrent les mêmes actions. <kbd>Ctrl</kbd> <kbd>K</kbd> ouvre la recherche : les
actions s'y font avec <kbd>Ctrl</kbd>, comme <kbd>Ctrl</kbd> <kbd>C</kbd>. Dans la fenêtre,
<kbd>Ctrl</kbd> <kbd>N</kbd> ajoute un lien, <kbd>Ctrl</kbd> <kbd>+</kbd> et <kbd>Ctrl</kbd> <kbd>-</kbd> règlent le zoom, <kbd>F11</kbd> le
plein écran, et <kbd>Ctrl</kbd> <kbd>Q</kbd> quitte.

`mnesie-desktop --search` ouvre la recherche seule, par-dessus les autres fenêtres, et la
referme si elle est ouverte. Relie cette commande à une touche dans les réglages de ton bureau.
Par exemple, avec niri :

```kdl
Mod+Space repeat=false { spawn "mnesie-desktop" "--search"; }
```

Un lien Instagram ou YouTube ajouté dans l'app est capturé puis décrit, par le Provider distant
s'il est configuré, sinon par le Provider local. Les notes et les thèmes choisis sont
enregistrés à côté des Captures, dans `annotations/`, sans les modifier.

## Relier un appareil

L'[app Android](android/README.md) reçoit les partages et garde une copie des fiches, reçue par
un relais chiffré : voir l'[ADR 0012](docs/adr/0012-one-web-app-for-pc-and-phone.md). Sur le PC,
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
[héberger le tien](relay/host/README.md). `mnesie relay leave` y efface tout.

## Claude Code

`mnesie mcp` est un serveur MCP local. Claude Code y retrouve une Source, lit sa Fiche et
enregistre ce qui te resservira :

```bash
claude mcp add --scope user mnesie -- mnesie mcp
```

| Outil | Rôle |
| --- | --- |
| `search` | Recherche de connaissance, un Résultat par Source, avec sa date d'ajout, son compte et ses outils. Filtre par thème, compte, outil ou date. Dit si un lien est déjà gardé. Sans mots, liste les derniers ajouts |
| `get_record` | Fiche décrite la plus récente du post : titre, thème, auteur, date, Énoncés, partie détaillée, liste des textes. Une Fiche décrite ne recopie pas ces textes |
| `read_text` | Caption, transcription ou texte à l'écran en entier |
| `view_images` | Photos du post ou images de la vidéo, quatre à la fois, avec leur instant et leur fichier |
| `save_note` | Enregistre une note que Claude a écrite. Elle reste sur tes appareils |
| `save_link` | Enregistre un lien, comme si tu l'avais partagé |
| `edit_record` | Change le titre, le thème, ta note, ou le texte d'une note de Claude. La version d'avant est gardée |
| `delete_record` | Retire une fiche, après ta confirmation dans le terminal. L'original reste sur le PC |

Demandez par exemple : « retrouve le reel sur les graphiques React et dis-moi
quels outils il cite », « qu'est-ce que j'ai enregistré cette semaine ? », ou « code cet écran en t'appuyant sur les dashboards que j'ai
enregistrés ». Les textes et les images lus sont transmis au modèle de Claude Code.

Claude enregistre aussi de lui-même : une méthode qui a marché, un piège et sa cause, une page qui a
réglé une question. Pas les décisions ni les choses à faire : c'est une mémoire, pas un suivi. Ces
fiches sont signées « Note de Claude Code » ou « ajouté par Claude Code ». Sur le PC, le menu d'une
fiche permet de la supprimer, puis d'annuler. Pour que Claude Code ne demande pas ton accord à chaque
ajout, autorise ces deux outils dans `~/.claude/settings.json` :

```json
{ "permissions": { "allow": ["mcp__mnesie__save_note", "mcp__mnesie__save_link"] } }
```

S'il n'enregistre rien, tes propres consignes prennent sans doute le dessus. Ajoute cette ligne à ton
`~/.claude/CLAUDE.md` :

> Mnésie (MCP `mnesie`) est notre second brain, pour se souvenir d'informations. Quand tu apprends
> quelque chose qui me resservira (une méthode qui marche, un piège et sa cause, une explication, une
> bonne page), enregistre-le de toi-même avec save_note ou save_link, puis dis-le en une ligne. Pas
> les décisions ni les choses à faire.

## Ligne de commande

La commande `mnesie` capture et cherche sans passer par l'app, pour les scripts et les agents.
Une Capture garde sa Preuve, ses médias, ses Extractions et leur provenance dans un Référentiel
local.

```bash
mnesie capture <fichier-ou-url> --policy safe-local@1
mnesie capture <url> --policy safe-web@1
mnesie job wait <job_id>
mnesie capture inspect <capture_id>
mnesie capture search "une expression"
```

`safe-web@1` capture les pages publiques, les vidéos et posts YouTube, et les publications
Instagram ou LinkedIn. Pour ces publications, Mnésie récupère la caption et les médias
dans leur ordre de publication. Chaque vidéo capturée produit aussi une
transcription locale via Parakeet et des keyframes via ffmpeg. Un profil Instagram
public donne sa bio et ses 12 derniers posts, légende et couverture seulement
([ADR 0018](docs/adr/0018-instagram-profile-as-one-source.md)).

Une vidéo YouTube de 3 heures au plus est gardée en 720p, avec ses chapitres et sa
description. Ses paroles viennent des sous-titres de sa langue d'origine, sinon de la
transcription locale, limitée à 40 minutes de vidéo
([ADR 0022](docs/adr/0022-youtube-videos.md)).

Un post YouTube est gardé avec son texte, ses images et son sondage, son quiz ou la vidéo
qu'il recommande, sans ses commentaires ([ADR 0027](docs/adr/0027-youtube-posts.md)).

La recherche parcourt les preuves textuelles, captions et transcriptions
publiées. Elle effectue actuellement une correspondance textuelle
insensible à la casse.

`mnesie knowledge search "<mots>"` retrouve une Source d'après ses Fiches de
connaissance, un Résultat par Source. Pour qu'un modèle distant décrive aussi les
images, voir [Providers de Dérivés](docs/derive-provider.md#provider-distant).

## Développement

```bash
nix develop
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo build
cargo test
mnesie-app-test
cargo machete
cargo deny check
```

Le devShell fournit `ffmpeg`, `parakeet-cli`, `yt-dlp`, les outils Rust et les
providers web emballés par le projet.

`mnesie-app-test` essaie l'app dans un navigateur, sur des reels inventés. Après un
changement dans `app/`, lancez `node app/version.mjs` : les téléphones ne prennent la
nouvelle version que si cette empreinte change. Pour voir l'app avec ces reels :

```bash
node app/test/demo.mjs /tmp/demo
XDG_DATA_HOME=/tmp/demo mnesie serve
```

`nix build .#appimage` construit l'AppImage, et `packaging/appimage/test.sh result` l'essaie dans
six distributions. Elle est décrite dans l'[ADR 0014](docs/adr/0014-appimage-from-the-nix-packages.md).

La fenêtre du PC a son propre shell, `nix develop .#desktop`. Après `cargo build` à la
racine, `mnesie-desktop-test` pilote la vraie fenêtre et garde ses captures d'écran dans
`target/desktop/`.

Le site vitrine vit dans `site/`, à part de l'app. Il reprend sa recherche
(`app/search.js`) et sa police, avec des souvenirs inventés. L'essai demande Playwright :

```bash
cd site && npm ci
npm run dev
npm run build && npm test
```

[`site/host/README.md`](site/host/README.md) décrit sa mise en ligne.

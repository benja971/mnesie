# Architecture

## Les dossiers

```
apps/        ce qui se lance
packages/    ce que plusieurs apps partagent
packaging/   l'AppImage
docs/        la documentation
```

| Dossier | Ce que c'est | Technique |
| --- | --- | --- |
| `apps/mnesie/` | La commande `mnesie` : capture, recherche, service local, MCP et synchronisation | Rust |
| `apps/mnesie/scripts/` | Ouvrir une page web et télécharger un fichier, sans atteindre le réseau local | Node, Playwright |
| `apps/desktop/` | `mnesie-desktop`, la fenêtre du PC autour de l'interface | Rust, GTK 4, WebKitGTK 6 |
| `apps/android/` | L'app Android autour de l'interface, et le menu « Partager » | Java, sans dépendance |
| `apps/relay/` | `mnesie-relay`, qui transmet les messages chiffrés | Rust, SQLite |
| `apps/site/` | Le site vitrine. Il reprend la police et la recherche de l'interface | Astro |
| `packages/interface/` | Les écrans, les mêmes sur le PC, Android et le web | JavaScript, CSS, sans build |
| `packaging/` | L'AppImage | Nix |

`cargo`, lancé à la racine, compile `mnesie`. `mnesie-desktop` et `mnesie-relay` sont des crates
séparées, avec chacune son `Cargo.lock` : compiler la commande ne demande ni GTK ni SQLite.

## Le trajet d'un contenu

Les chemins en `src/` sont dans `apps/mnesie/`.

1. **Un lien ou un fichier arrive** : par l'app (`src/agent/serve.rs`), un téléphone
   (`src/agent/sync.rs`), Claude Code (`src/agent/mcp.rs`) ou la commande.
2. **Un Job est écrit sur le disque**, puis un processus à part l'exécute. Un arrêt du PC ne perd
   donc rien. Deux Jobs tournent ensemble (`src/agent/admission.rs`).
3. **La Capture** garde l'original et en extrait les textes : `social_capture.rs`,
   `youtube_capture.rs`, `youtube_post.rs`, `instagram_profile.rs` et `web_capture.rs`, dans
   `src/agent/`. Les outils externes (`ffmpeg`, `yt-dlp`, `tesseract`…) sont bornés en durée et en
   disque par `src/resource.rs`. Une Capture publiée ne change plus.
4. **La Fiche** est écrite deux fois : tout de suite depuis les textes (`src/local_derive.rs`), puis
   par le modèle distant s'il est configuré (`src/remote_derive.rs`).
5. **L'Entrée** réunit les Captures et les Fiches d'une même Source (`src/agent/entries.rs`). C'est ce
   que montrent l'app et le téléphone.
6. **La recherche** se fait avec Tantivy sur le PC (`src/agent.rs`). `packages/interface/search.js`
   en est une copie en JavaScript, pour chercher PC éteint. Un test compare les deux
   (`packages/interface/test/search.test.mjs`).

Tout est dans `~/.local/share/mnesie`, en fichiers JSON à côté des médias. L'index de recherche se
reconstruit depuis ces fichiers. La configuration est dans `~/.config/mnesie/config.toml`, avec ses
réglages décrits dans `src/config.rs`.

## Par où commencer

| Pour changer | Lire |
| --- | --- |
| Un écran ou un raccourci | `packages/interface/app.js`, puis le module du même nom que l'écran |
| Ce qui est tiré d'un reel | `src/agent/social_capture.rs`, `src/frames.rs`, `src/transcribe.rs` |
| Ce que le modèle écrit dans une fiche | `src/remote_derive.rs`, `src/detail_derive.rs` |
| L'appel au modèle distant | `src/inference.rs`, puis un fichier par service dans `src/inference/` |
| Le choix de l'IA et sa clé | `src/ai.rs`, `src/agent/own_ai.rs`, `packages/interface/ai-page.js` |
| Le classement des résultats | `ranked_knowledge` dans `src/agent.rs`, et `packages/interface/search.js` |
| Un outil du MCP | `src/agent/mcp.rs`, `src/agent/library.rs` |
| Les Agents connectés et leurs sessions | `src/agent/assistants.rs`, `src/agent/sessions.rs`, `packages/interface/assistants.js` |
| Le choix du Relais | `src/agent/account.rs`, `src/relay.rs`, `packages/interface/relay-page.js` |
| Le nom et les dates des Appareils reliés | `src/agent/devices.rs`, `src/relay.rs` |
| Un message entre PC et téléphone | [`apps/relay/README.md`](../apps/relay/README.md), `src/agent/sync.rs`, `packages/interface/phone.js` |

`src/agent.rs` est le plus gros fichier, près de 7 000 lignes. Il contient encore ensemble les
arguments de la commande, les Jobs, la capture des fichiers locaux et les deux index. Ses sous-modules,
dans `src/agent/`, ont chacun un seul sujet, dit dans leurs premières lignes pour la plupart.

Le code emploie les mots du [glossaire](../CONTEXT.md). Les choix importants ont leur page dans
[`adr/`](adr/).

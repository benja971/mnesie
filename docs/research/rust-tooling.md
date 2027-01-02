# Outils runtime

Le binaire s’appuie sur des Providers locaux, isolés par budget de durée et
d’espace disque.

| Besoin | Outil |
| --- | --- |
| Métadonnées Instagram | `yt-dlp` |
| Acquisition HTTP bornée | `mnesie-binary-acquirer` |
| Pages rendues | `mnesie-page-renderer` et Playwright |
| Audio et keyframes | `ffmpeg` et `ffprobe` |
| Transcription locale | `parakeet-cli`, du paquet `whisper-cpp` |

Les commandes sont lancées via `ResourceBudget`, qui les place dans un groupe
de processus, borne leurs diagnostics en mémoire et les interrompt quand une
Policy arrive à échéance.

Ceux qui lisent un contenu reçu d'Internet sont aussi [enfermés](../security/outils-enfermes.md), avec
les crates `landlock` et `seccompiler`. Elles posent les règles sans code `unsafe` ni programme à
installer. `bubblewrap` a été écarté : il demande des espaces de noms, qu'Ubuntu refuse à une AppImage.

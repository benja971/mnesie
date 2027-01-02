# Tes données sur le disque

Ta bibliothèque est un dossier de fichiers ordinaires : du JSON, des textes et les médias d'origine.
Rien n'y est chiffré et aucune base de données n'est nécessaire pour la lire. Cette page dit où est
chaque chose, comment la sauvegarder, et comment la lire sans Mnésie.

| Dossier | Contenu | À sauvegarder |
| --- | --- | --- |
| `~/.local/share/mnesie/` | La bibliothèque, les clés des appareils reliés et le modèle de transcription | oui, sauf le modèle |
| `~/.config/mnesie/` | `config.toml` : le modèle distant, le relais, la transcription | oui, si tu l'as réglé |
| `~/.cache/mnesie/` | Miniatures et durées des vidéos | non, tout se recalcule |
| `~/.local/state/mnesie/` | Taille de la fenêtre, et un repère propre à ce PC | non |

`XDG_DATA_HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME` et `XDG_STATE_HOME` déplacent ces dossiers.

## Sauvegarder

Attends la fin des Envois en cours, puis :

```bash
tar -czf ~/mnesie.tar.gz -C ~ \
  --exclude=mnesie/models --exclude=mnesie/v2/index --exclude=mnesie/v2/knowledge-index \
  .local/share/mnesie .config/mnesie
```

Sans `~/.config/mnesie`, enlève `.config/mnesie` de la commande. Le modèle se télécharge de nouveau,
et les deux index se reconstruisent.

**Garde cette archive comme un mot de passe.** En plus de tes contenus en clair, elle contient les
clés de tes appareils et le jeton du relais, dans `mnesie/relay/`, et la clé de ton IA si ce PC n'a
pas de trousseau, dans `mnesie/ai-key.json`. Pour une copie sans ces secrets, ajoute
`--exclude=mnesie/relay --exclude=mnesie/ai-key.json` : il faudra alors relier chaque appareil et
donner la clé de nouveau.

La copie que garde le téléphone n'est pas une sauvegarde : il n'a ni les vidéos, ni les originaux.

## Restaurer, ou changer de PC

Fais-le avant la première ouverture de Mnésie sur le nouveau PC. S'il y a déjà un dossier
`~/.local/share/mnesie`, arrête Mnésie et mets ce dossier de côté.

```bash
tar -xzf ~/mnesie.tar.gz -C ~
mnesie knowledge index rebuild
mnesie capture index rebuild
```

Les fiches, les notes et les thèmes reviennent, et les fiches retirées le restent. Les appareils
reliés continuent sans nouveau QR code. Sans les deux dernières commandes, l'app marche, mais la
recherche de Claude Code et celle du terminal répondent `index_unavailable`.

- **Un seul PC à la fois.** Deux PC avec la même copie de `relay/` se partageraient les messages du
  téléphone : chacun n'en recevrait qu'une partie. Arrête Mnésie sur l'ancien. Fermer la fenêtre ne
  suffit pas : la réception continue en arrière-plan, avec `mnesie sync`.
- **Ouvre Mnésie une fois sur le nouveau PC**, avec l'AppImage. La synchronisation reprend ensuite à
  chaque ouverture de session.
- **`config.toml` contient des chemins complets.** Si ton nom d'utilisateur change, corrige
  `models_dir`, et les fichiers de clés que désignent `api_key_file` et `token_file`. Ces deux
  fichiers sont à copier aussi.

## Ce qu'il y a dans la bibliothèque

```
~/.local/share/mnesie/
  models/              le modèle de transcription
  relay/               secrets : compte du relais, clés et état de chaque appareil
  ai.json              l'IA choisie dans l'app, sans sa clé
  ai-key.json          sa clé, seulement si ce PC n'a pas de trousseau
  drops/               fichiers déposés, le temps de les capturer
  v2/
    captures/          un dossier par Capture : l'original, les textes et les Fiches
    annotations/       ta note, le thème et le titre corrigés, un fichier par Entrée
    additions/         ce qu'un Agent comme Claude Code a ajouté : qui, quand, sous quel titre
    removed/           un fichier vide par Entrée retirée
    jobs/              la file d'attente et l'historique des Envois
    forgotten-sends/   les échecs que tu as effacés de la liste des Envois
    sessions/          les 100 dernières sessions des Agents : recherches et fiches lues
    knowledge-index/   index des fiches, `mnesie knowledge index rebuild` le refait
    index/             index des textes bruts, `mnesie capture index rebuild` le refait
    capture-keys/      verrous, sans contenu, comme les fichiers .lock
    capture-ledgers/
    cursors/           pages suivantes des recherches du terminal
    descriptions-wanted.json   les fiches que tu as demandé à l'IA de décrire
```

Une Entrée est ce que l'app appelle une fiche : une source, avec sa dernière Fiche et tes corrections.
Le [glossaire](../../CONTEXT.md) définit ces mots.

L'essentiel tient dans quatre dossiers : `captures/`, `annotations/`, `additions/` et `removed/`. Avec
eux seuls, l'app montre les mêmes fiches. Les autres ne gardent que l'historique et les appareils.

### Une Capture

L'original et les textes d'une Capture publiée ne changent plus : ce qu'un modèle en écrit s'ajoute
dans `derivatives/`. Une page relue qui a changé donne une autre Capture, à côté, comme une vidéo
reçue avant le modèle de transcription. Pour un post Instagram :

```
captures/capture-<identifiant>/
  manifest.json                    la source, la date, la liste des originaux et des textes
  ledger.jsonl                     ce qui lui est arrivé, une ligne par événement
  proofs/                          les originaux
    instagram-metadata.json
    media-0.mp4
  extractions/                     ce que Mnésie en a tiré
    caption.txt                    la légende
    media-0/transcription.txt      les paroles
    media-0/frames/                les images de la vidéo, et le texte lu dessus
  derivatives/derive-<identifiant>/
    content                        la Fiche ou sa Partie détaillée, en JSON
    context.json                   ce qui a servi à l'écrire
    manifest.json                  qui l'a écrite, et à partir de quoi
```

Un fichier que tu as ajouté est dans `proofs/source`, sans son extension : `manifest.json` donne son
type, dans `proof.mime`, et le chemin d'où il a été lu, dans `source.locator`. Pour un fichier déposé
dans l'app ou envoyé par le téléphone, c'est celui d'une copie temporaire. Une page web a son texte dans
`extractions/page.md` et sa copie dans `proofs/dom.html`.

Chaque fichier cité dans `manifest.json` y porte son empreinte SHA-256 et sa taille. Les chemins sont
relatifs à la Capture, et les dates en secondes Unix.

### Une Fiche

Une Capture peut en avoir plusieurs. L'app montre la plus récente, et préfère celle d'un modèle distant
à celle écrite sur le PC. Voici ce qu'un modèle distant écrit, raccourci :

```json
{
  "format_version": 1,
  "recipe": "knowledge-card",
  "knowledge_core": {
    "title": "Une barre latérale qui se replie",
    "theme": "Dashboard",
    "search_terms": ["menu", "navigation"],
    "statements": [
      {
        "id": "description-resume",
        "kind": "interpretation",
        "text": "Le reel montre comment gagner de la place…",
        "anchors": [{ "reference": { "artifact_id": "extraction-caption", "sha256": "…" } }]
      }
    ],
    "coverage": []
  }
}
```

`statements` contient les phrases de la Fiche. `anchors` dit de quel texte ou de quelle image chacune
vient. `description-resume` est le résumé. Une Fiche écrite sur le PC n'a ni titre ni thème : l'app
déduit le titre de la source.

Une source qui apprend à faire quelque chose a aussi une Partie détaillée, avec ses règles et ses
étapes. C'est un autre dossier de `derivatives/`, où `recipe` vaut `detail`.

Ta note et tes corrections ne touchent jamais la Fiche. Elles sont dans `annotations/` et passent
devant :

```json
{ "theme": "Dashboard", "note": "À essayer dimanche", "updated_at": 1798868837 }
```

Le nom de ce fichier est l'identifiant de la fiche dans l'app, le même que dans son adresse
`#/reel/…`. Il dépend du lien, ou du contenu pour un fichier, et non de la Capture : relire une page
garde ta note.

## Lire sa bibliothèque sans Mnésie

Avec `jq`, la source et les phrases de chaque Fiche :

```bash
cd ~/.local/share/mnesie/v2/captures
for capture in */; do
  jq -r '.source.locator' "$capture/manifest.json"
  cat "$capture"/derivatives/*/content | jq -r '.knowledge_core.statements[]?.text'
done
```

Ce format n'est pas une API : `format_version` change quand une version de Mnésie ne pourrait plus lire
l'ancien. Pour un programme, préfère [la ligne de commande](ligne-de-commande.md), qui répond en JSON,
ou [le serveur MCP](claude-code.md).

Ne modifie pas ces fichiers à la main pendant que Mnésie tourne.

## Effacer pour de bon

« Supprimer » retire la fiche de l'app et du téléphone, mais garde l'original, pour pouvoir annuler.
Pour effacer aussi l'original, arrête Mnésie, supprime le dossier de chacune de ses Captures, puis
reconstruis les deux index comme pour une restauration. Une page ou une vidéo peut en avoir plusieurs.

Il en reste alors des traces : ta note dans `annotations/`, le titre dans `additions/`, l'adresse ou le
chemin dans `jobs/`, le fichier déposé dans `drops/` jusqu'à la prochaine ouverture de l'app, et tout le
contenu dans tes anciennes sauvegardes.

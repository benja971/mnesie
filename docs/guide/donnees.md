# Tes données sur le disque

Ta bibliothèque est un dossier de fichiers ordinaires : du JSON, des textes et les médias d'origine.
Rien n'y est chiffré et aucune base de données n'est nécessaire pour la lire. Cette page dit où est
chaque chose, comment la sauvegarder, et comment la lire sans Mnésie.

| Dossier | Contenu | À sauvegarder |
| --- | --- | --- |
| `~/.local/share/mnesie/` | La bibliothèque, les clés des appareils reliés et le modèle de transcription | oui, sauf le modèle |
| `~/.config/mnesie/` | `config.toml` : le modèle distant, le relais, la transcription | oui, si tu l'as réglé |
| `~/.cache/mnesie/` | Miniatures et durées des vidéos | non, tout se recalcule |
| `~/.local/state/mnesie/` | Taille de la fenêtre | non |

`XDG_DATA_HOME`, `XDG_CONFIG_HOME`, `XDG_CACHE_HOME` et `XDG_STATE_HOME` déplacent ces dossiers.

## Sauvegarder

Attends la fin des ajouts en cours, puis :

```bash
tar -czf ~/mnesie.tar.gz -C ~/.local/share \
  --exclude=mnesie/models --exclude=mnesie/v2/index --exclude=mnesie/v2/knowledge-index \
  mnesie
```

Le modèle, 669 Mo, se télécharge de nouveau. Les deux index se reconstruisent.

**Garde cette archive comme un mot de passe.** En plus de tes contenus en clair, elle contient les
clés de tes appareils et le jeton du relais, dans `mnesie/relay/`. Pour une copie sans ces secrets,
ajoute `--exclude=mnesie/relay` : il faudra alors relier chaque appareil de nouveau.

La copie que garde le téléphone n'est pas une sauvegarde : il n'a ni les vidéos, ni les originaux.

## Restaurer, ou changer de PC

Fais-le avant la première ouverture de Mnésie sur le nouveau PC. S'il y a déjà un dossier
`~/.local/share/mnesie`, ferme Mnésie, arrête `mnesie sync` et mets ce dossier de côté.

```bash
mkdir -p ~/.local/share
tar -xzf ~/mnesie.tar.gz -C ~/.local/share
mnesie knowledge index rebuild
mnesie capture index rebuild
```

Les fiches, les notes et les thèmes reviennent, et les fiches retirées le restent. Les appareils
reliés continuent sans nouveau QR code. Sans les deux dernières commandes, l'app marche, mais la
recherche de Claude Code et celle du terminal répondent `index_unavailable`.

- **Un seul PC à la fois.** Deux PC avec la même copie de `relay/` se partageraient les messages du
  téléphone : chacun n'en recevrait qu'une partie. Arrête Mnésie sur l'ancien.
- **`config.toml` contient des chemins complets.** Si ton nom d'utilisateur change, corrige
  `models_dir`, et les fichiers de clés que désignent `api_key_file` et `token_file`. Ces deux
  fichiers sont à copier aussi.

## Ce qu'il y a dans la bibliothèque

```
~/.local/share/mnesie/
  models/              le modèle de transcription
  relay/               secrets : compte du relais, clés et état de chaque appareil
  drops/               fichiers déposés, le temps de les capturer
  v2/
    captures/          un dossier par Capture : l'original, les textes et les Fiches
    annotations/       ta note, le thème et le titre corrigés, un fichier par fiche
    additions/         ce qu'un agent comme Claude Code a ajouté : qui, quand, sous quel titre
    removed/           un fichier vide par fiche retirée
    jobs/              la file d'attente et l'historique des ajouts
    forgotten-sends/   les échecs que tu as effacés de la liste des ajouts
    sessions/          les 100 dernières sessions des agents : recherches et fiches lues
    knowledge-index/   index des fiches, reconstruit à la demande
    index/             index des textes bruts, reconstruit à la demande
    capture-keys/      verrous, sans contenu, comme les fichiers .lock
    capture-ledgers/
    cursors/           pages suivantes des recherches du terminal
```

L'essentiel tient dans quatre dossiers : `captures/`, `annotations/`, `additions/` et `removed/`. Avec
eux seuls, l'app montre les mêmes fiches. Les autres ne gardent que l'historique et les appareils.

### Une Capture

Une Capture publiée ne change plus : seules ses Fiches s'ajoutent, dans `derivatives/`. Une page relue
qui a changé donne une autre Capture, à côté. Pour un post Instagram :

```
captures/capture-<identifiant>/
  manifest.json                    la source, la date, et la liste de tout ce qui suit
  ledger.jsonl                     ce qui lui est arrivé, une ligne par événement
  proofs/                          les originaux
    instagram-metadata.json
    media-0.mp4
  extractions/                     ce que Mnésie en a tiré
    caption.txt                    la légende
    media-0/transcription.txt      les paroles
    media-0/frames/                les images de la vidéo, et le texte lu dessus
  derivatives/derive-<identifiant>/
    content                        la Fiche, en JSON malgré l'absence d'extension
    context.json                   ce qui a servi à l'écrire
    manifest.json                  qui l'a écrite, et à partir de quoi
```

Un fichier que tu as ajouté est dans `proofs/source`, sans son extension : `manifest.json` donne son
type, dans `proof.mime`, et son ancien chemin, dans `source.locator`. Une page web a son texte dans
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
vient. `description-resume` est le résumé. Une Fiche écrite sur le PC n'a souvent ni titre ni thème :
l'app les déduit de la source.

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
Pour effacer aussi l'original, ferme Mnésie, supprime le dossier de sa Capture, puis reconstruis les
deux index comme pour une restauration. Une page relue a plusieurs Captures. L'adresse du lien, ou le
chemin du fichier, reste dans `jobs/`, et le contenu dans tes anciennes sauvegardes.

`mnesie relay leave` efface ce que le relais garde, et `mnesie --uninstall` laisse la bibliothèque en
place.

# La ligne de commande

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

Sans l'app, `mnesie --download-model` télécharge le Modèle qui transcrit les vidéos, 669 Mo.

`safe-web@1` capture les pages publiques, les vidéos et posts YouTube, et les publications
Instagram ou LinkedIn. Pour ces publications, Mnésie récupère la caption et les médias
dans leur ordre de publication. Chaque vidéo capturée produit aussi une
transcription locale via Parakeet et des keyframes via ffmpeg. Un profil Instagram
public donne sa bio et ses 12 derniers posts, légende et couverture seulement
([ADR 0018](../adr/0018-instagram-profile-as-one-source.md)).

Une vidéo YouTube de 3 heures au plus est gardée en 720p, avec ses chapitres et sa
description. Ses paroles viennent des sous-titres de sa langue d'origine, sinon de la
transcription locale, limitée à 40 minutes de vidéo
([ADR 0022](../adr/0022-youtube-videos.md)).

Un post YouTube est gardé avec son texte, ses images et son sondage, son quiz ou la vidéo
qu'il recommande, sans ses commentaires ([ADR 0027](../adr/0027-youtube-posts.md)).

`capture search` cherche ces mots tels quels dans les textes capturés, sans tenir compte des
majuscules.

## Chercher comme dans l'app

L'app cherche dans les Fiches, pas dans les textes bruts. `knowledge batch` capture des Sources et
écrit leurs Fiches, ici sans modèle distant :

```bash
mnesie knowledge batch --source <fichier-ou-url> \
  --capture-policy safe-web@1 --derive-policy safe-local@1 \
  --recipe knowledge-card --provider mnesie-local-derive
mnesie job wait <job_id>
mnesie knowledge search "ce dont je me souviens"
```

Pour un fichier, la Policy est `safe-local@1`. `knowledge search` donne un Résultat par Source,
avec ses raisons. Avant la première Fiche, il répond `index_unavailable`. Pour qu'un modèle distant
décrive aussi les images, voir [Providers de Dérivés](../derive-provider.md#provider-distant).

# Mnésie dans Claude Code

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
| `save_link` | Enregistre un lien, comme si tu l'avais partagé. Pour une page web, tu confirmes d'abord l'adresse |
| `edit_record` | Change le titre, le thème, ta note, ou le texte d'une note de Claude. La version d'avant est gardée |
| `delete_record` | Retire une fiche, après ta confirmation dans le terminal. L'original reste sur le PC |

Demande par exemple : « retrouve le reel sur les graphiques React et dis-moi
quels outils il cite », « qu'est-ce que j'ai enregistré cette semaine ? », ou « code cet écran en t'appuyant sur les dashboards que j'ai
enregistrés ». Les textes et les images lus sont transmis au modèle de Claude Code.

Claude enregistre aussi de lui-même : une méthode qui a marché, un piège et sa cause, une page qui a
réglé une question. Pas les décisions ni les choses à faire : c'est une mémoire, pas un suivi. Ces
fiches sont signées « Note de Claude Code » ou « ajouté par Claude Code ». Sur le PC, le menu d'une
fiche permet de la supprimer, puis d'annuler. Pour que Claude Code ne demande pas ton accord à chaque
note et à chaque post, autorise ces deux outils dans `~/.claude/settings.json`. Une page web attend
toujours ta confirmation, parce que ton PC va l'ouvrir.

```json
{ "permissions": { "allow": ["mcp__mnesie__save_note", "mcp__mnesie__save_link"] } }
```

S'il n'enregistre rien, tes propres consignes prennent sans doute le dessus. Ajoute cette ligne à ton
`~/.claude/CLAUDE.md` :

> Mnésie (MCP `mnesie`) est notre second brain, pour se souvenir d'informations. Quand tu apprends
> quelque chose qui me resservira (une méthode qui marche, un piège et sa cause, une explication, une
> bonne page), enregistre-le de toi-même avec save_note ou save_link, puis dis-le en une ligne. Pas
> les décisions ni les choses à faire.

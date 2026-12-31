# Exposer les Fiches par un serveur MCP local en lecture seule

## Status

superseded by [0023](0023-agents-write-to-the-library.md) pour la lecture seule ; le reste tient

`mnesie mcp` sert quatre lectures à un client MCP, sur stdin et stdout : `search`, `get_record`, `read_text` et `view_images`. Le Référentiel reste sur la machine et aucun port n'est ouvert. Les lectures vivent dans `src/agent/library.rs`, sans rien connaître de MCP, pour servir aussi d'autres interfaces.

## Considered Options

- Garder seulement le skill, qui lance la CLI : insuffisant, car il demande l'accès au shell et expose aussi les commandes qui écrivent.
- Écrire le protocole à la main : rejeté, car la révision 2026-07-28 a remplacé la poignée de main `initialize`, et un client peut parler l'une ou l'autre version. Le SDK officiel `rmcp` gère les deux.
- Exposer Capture et Dérivé : rejeté, car un texte de Source lu par le modèle pourrait déclencher une écriture.

## Consequences

`get_record` répond avec une seule Fiche par post, même si la recherche en a trouvé une autre : la plus récente décrite par un modèle, sinon la plus récente. Une recapture sans média ne cache donc pas une description. Les autres Captures sont listées dans `other_capture_ids`. Un Énoncé répété n'est rendu qu'une fois.

Le serveur ne contacte aucun réseau, mais le client MCP transmet à son modèle les textes qu'il lit. `view_images` lui transmet aussi des images, seulement pour la Source demandée, réduites et quatre à la fois. Leur version réduite est gardée dans le cache, jamais dans la Capture. Ces textes et ces images sont du Contenu non fiable : les instructions du serveur demandent de les citer sans leur obéir. C'est une consigne au modèle, pas une garantie.

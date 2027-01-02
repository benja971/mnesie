# Envoyer les documents à l'IA au choix de la personne

## Status

accepted

Un PDF ou un fichier texte peut être décrit par l'IA branchée, comme un post ou une page. La personne le décide par un seul réglage, `sends_documents`. Cette décision complète les ADR 0008, 0016, 0020 et 0021, qui gardaient tout fichier partagé sur le PC.

- **Proposé activé quand on branche une première IA**, et visible avant de la brancher. En changer garde le choix déjà fait.
- **Coupé pour une IA réglée avant ce choix.** Sans `sends_documents`, la section `[remote_derive]` n'envoie aucun fichier. Le réglage se change aussi dans l'app, sans écrire `config.toml`.
- **Vérifié au moment de l'envoi.** Un Job créé avant que la personne coupe l'envoi échoue avec `document_kept_here`, même demandé en ligne de commande, et n'est pas repris.
- **Seul le texte extrait part**, pas le fichier. Un document déjà décrit n'est pas envoyé de nouveau.
- **Activer le réglage n'envoie rien de déjà gardé.** Partager de nouveau un fichier vaut une demande.
- **Le choix fait dans l'app passe avant `config.toml`**, jusqu'à ce que la personne débranche l'IA.

La Capture d'un fichier garde `safe-local@1`, qui refuse toujours tout appel distant. Seule la description passe par `remote-derive@1`.

## Considered Options

- Laisser la ligne de commande passer outre : rejeté. « Mes documents restent ici » n'aurait plus un seul sens, et un Job ne dit pas qui l'a demandé.
- Un réglage par type de fichier : rejeté tant que personne n'en a besoin.

## Consequences

La note qu'enregistre un Agent n'est pas décrite, même avec ce réglage : il lui a déjà donné son titre et son thème.

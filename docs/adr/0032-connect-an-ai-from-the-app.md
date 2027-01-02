# Brancher son IA depuis l'app

## Status

accepted

L'IA qui décrit les Sources se choisit dans la page IA des Paramètres : OpenAI, Anthropic, Ollama sur ce PC, ou un serveur compatible avec l'API d'OpenAI. Une seule sert à la fois. Cette décision complète l'ADR 0008.

- **Le choix fait dans l'app passe avant config.toml.** Comme pour le relais (ADR 0031), Mnésie n'écrit pas ce fichier. Débrancher l'IA vaut aussi pour celle de config.toml, que la page propose de reprendre.
- **La clé va dans le trousseau du système**, par `secret-tool` et son entrée standard. Sans trousseau, elle va dans un fichier que seul son propriétaire lit, et la page le dit. L'app ne la réaffiche jamais.
- **Une clé ne sert qu'à l'adresse pour laquelle elle a été donnée.** Changer de modèle la garde. Changer d'adresse la laisse de côté, puis l'efface une fois la nouvelle IA branchée.
- **HTTP n'est permis que sur ce PC et un réseau privé**, d'après l'adresse réellement atteinte.
- **L'essai n'envoie rien de la personne.** Il demande de lire un nombre sur une image de Mnésie, ce qui vérifie d'un coup la clé, le modèle, la lecture des images et le format des réponses.

## Considered Options

- Écrire le choix dans config.toml, comme le prévoyait la spec : rejeté depuis l'ADR 0031. Le fichier peut être en lecture seule avec Nix.
- `secret-tool lookup` : rejeté. Sur un trousseau verrouillé, il ouvre une fenêtre ou échoue sans dire pourquoi. `search` distingue un trousseau verrouillé d'une clé absente, sans rien ouvrir.
- Une bibliothèque Rust pour le trousseau : rejetée. Mnésie lance déjà ses outils en processus séparés, et n'a besoin que de trois actions.

## Consequences

Un trousseau verrouillé fait échouer la description avec `ai_keyring_locked`. Un essai coûte une courte demande chez un service payant.

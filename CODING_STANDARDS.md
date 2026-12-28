# Standards de code

Règles de jugement à vérifier en review. Le mécanique est imposé par les outils et n'est pas répété ici : `rustfmt`, clippy (`[lints]` de chaque `Cargo.toml`), `cargo deny`, `cargo machete` et la CI. Une erreur mécanique qui revient en review devient un lint.

## Erreurs et lints

- Corriger le code passe avant toute exception à un lint. Une exception inévitable s'écrit `#[expect(lint, reason = "...")]`, sur la plus petite portée possible.
- Une PR qui retire ou affaiblit un lint dit pourquoi dans sa description.
- Le code de production remonte chaque erreur avec `?` jusqu'à qui sait la traiter. Aucun chemin ne panique.
- Une erreur traitée sans être remontée laisse une trace.
- Un traitement par lot isole chaque élément : un élément invalide n'arrête pas les autres.
- Une valeur dictée par un tiers (délai, taille) est bornée avant usage.

## Types

- Un cas impossible est impossible à écrire : le type l'interdit à la compilation.
- Une valeur avec un invariant a son type, un champ privé et un constructeur qui valide.
- Des états distincts sont les variantes d'une `enum`, chacune avec ses données. Un choix entre comportements est une `enum`, pas un `bool`.
- Un `match` sur une enum du projet liste chaque variante.
- Une valeur magique est une `const` nommée.
- Une abstraction (trait, générique, paramètre) répond à un deuxième usage réel.

## Fonctions et modules

- Une fonction est pure par défaut. Les lectures, écritures et appels restent aux bords.
- Un paramètre seulement lu s'emprunte (`&str`, `&[T]`, `&Path`). Un `.clone()` existe parce que deux propriétaires sont nécessaires.
- Une conversion passe par les traits standard (`From`, `TryFrom`, `FromStr`, `Display`).
- Un module correspond à une responsabilité, et chaque élément a la plus petite visibilité qui suffit.
- Un nom dit ce que fait la chose, sans suffixe creux (`Manager`, `Helper`) et sans répéter le module.
- Une dépendance s'ajoute pour un vrai besoin, après la bibliothèque standard et les dépendances déjà là.

## Interface

- Toute action a un retour visible. Un échec dit quoi et quoi faire, jamais une erreur brute seule.

## Langue

- Identifiants et noms de tests Rust en anglais. Commentaires, documentation et textes affichés en français.
- Les concepts du domaine portent le nom donné par `CONTEXT.md`.
- Un commentaire explique pourquoi, le code dit quoi.

## Tests

- Un test vérifie un comportement par l'interface publique, et son nom décrit ce comportement.
- Un test est déterministe, et un test d'erreur vérifie l'erreur renvoyée.
- Chaque borne a un test à la borne et juste au-delà. Chaque entrée externe a un test par forme invalide.
- Un bug corrigé arrive avec le test qui le reproduit.
- Un réglage d'outil est vérifié : mis en défaut volontairement, l'outil réagit.

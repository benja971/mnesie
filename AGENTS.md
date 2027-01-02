# Consignes pour les agents

Pour un humain, [CONTRIBUTING.md](CONTRIBUTING.md) suffit.

## Développement

### Environnement

`nix develop` (ou `direnv allow`) fournit la toolchain Rust (nixpkgs stable) et les dépendances
runtime (`ffmpeg`, `parakeet-cli`, `yt-dlp`). Lancer `cargo` à travers ce shell quand Nix est là ; sinon,
suivre `CONTRIBUTING.md`.

### Branches

`main` (prod) ← `develop` (intermédiaire) ← branches de travail (`feature/*`, `ticket/*`,
`fix/*`). Jamais de commit direct sur `main` ou `develop` : une branche, une PR, un merge.
`develop` est la branche par défaut du repo GitHub. `develop` → `main` se fait périodiquement,
pas à chaque PR.

### CI/CD (`.github/workflows/ci.yml`)

- **`check`** : sur chaque push/PR vers `main`/`develop`. `cargo fmt --check`, `cargo clippy
  --all-targets -- -D warnings`, `cargo build`, `cargo test`, et pour l'interface `tsc` et ses tests. Doit passer avant tout merge.
- **`appimage`** puis **`appimage-test`** : construit l'AppImage avec Nix, puis l'essaie sans Nix
  sur Ubuntu et dans d'autres distributions en conteneur.
- **`release`** : seulement sur un tag `v*` (ex. `v1.0.0`) qui passe les autres jobs. Joint
  `mnesie-x86_64.AppImage`, `mnesie.apk` et `SHA256SUMS` à une **release GitHub**. Le site
  vitrine pointe vers ces noms dans `/releases/latest` : ne pas les changer. GitHub y ignore les
  préversions, donc un tag avec un tiret (`v1.0.0-beta`) n'y apparaît pas. Aucune release n'est
  créée par un simple push ou merge de PR. Un lancement à la main du workflow prépare les mêmes
  fichiers, dans l'artefact `release-preview`, sans rien publier.

### Convention de commit

À partir de maintenant, préfixer les messages de commit en **Conventional Commits** :
`feat: ...`, `fix: ...`, `chore: ...`, `docs: ...`, `refactor: ...`, `test: ...`, `ci: ...`.
Le job `release` génère le changelog de chaque release via `git-cliff` (`orhun/git-cliff-action`
dans `.github/workflows/ci.yml`), qui classe les entrées d'après ce préfixe. Pas rétroactif :
l'historique déjà commité (en français, sans préfixe) reste tel quel, il tombera dans une
section générique du changelog généré. Pas de `CHANGELOG.md` versionné dans le repo : le
changelog vit uniquement dans le corps de chaque release GitHub.

### Conventions de code

- `CODING_STANDARDS.md` : règles de jugement pour la review. Les dépendances passent `cargo deny`
  (`deny.toml`) et `cargo machete`.
- `apps/` contient ce qui se lance, `packages/` ce que plusieurs apps partagent,
  `packaging/` l'AppImage. Pas d'autre dossier de code à la racine.
- `apps/desktop/` est une crate à part, avec le shell `nix develop .#desktop`. Ses lints complètent ceux
  du CLI ; les reprendre dans toute nouvelle crate.
- Lints clippy stricts dans `apps/mnesie/Cargo.toml` (`[lints.clippy]`) : `pedantic`/`nursery` en `deny`, plus
  anti-panic explicite (`unwrap_used`, `expect_used`, `panic`, `panic_in_result_fn`, etc.).
  `anyhow` + `.context(...)` à chaque point d'échec, jamais de raccourci qui paniquerait.
- Un module se nomme `src/foo.rs`, jamais `src/foo/mod.rs` (style pré-2018) : c'est une règle de
  résolution du fichier racine du module, pas une interdiction de sous-dossier. Si `foo` a besoin
  de sous-modules, ils vivent dans `src/foo/` à côté de `src/foo.rs`. Pas de `lib.rs` sauf besoin
  futur (second binaire, tests appelant directement les fonctions).
- Vocabulaire du domaine dans `CONTEXT.md` (Source, Pipeline, Worker, Sortie, Modèle) : à utiliser
  de façon cohérente dans le code et les tickets, pas de synonymes.

### Doc du projet

- `docs/README.md` : sommaire de la doc. `docs/architecture.md` : plan du code, à tenir à jour quand un
  module ou un programme change de rôle. Le `README.md` reste court : le détail va dans `docs/guide/`.
- `docs/spec/` : specs fonctionnelles publiées (une par effort de wayfinder/to-spec).
- `docs/research/rust-tooling.md` : choix de crates et décisions techniques, avec justification.
- `CONTEXT.md` : glossaire du domaine.

## Agent skills

### Issue tracker

Issues tracked as GitHub issues (github.com/benja971/mnesie) via `gh` CLI. See `docs/agents/issue-tracker.md`.

### Triage labels

Default label vocabulary (needs-triage, needs-info, ready-for-agent, ready-for-human, wontfix). See `docs/agents/triage-labels.md`.

### Domain docs

Single-context layout (CONTEXT.md + docs/adr/ at repo root). See `docs/agents/domain.md`.

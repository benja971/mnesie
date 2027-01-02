# Relier le téléphone par un relais qui ne lit rien

## Status

accepted

Les Captures et le calcul restent sur le laptop. Le téléphone et le laptop sont rarement en ligne ensemble : un relais hébergé garde donc leurs messages en attente. Il ne reçoit que des enveloppes chiffrées par une clé échangée par QR code, et les efface après l'accusé de réception. Le protocole est décrit dans `apps/relay/README.md`.

Le relais est un crate autonome dans `apps/relay/`, avec son propre `Cargo.lock`. Le CLI ne dépend pas d'un serveur HTTP, et l'image Docker ne compile pas le CLI.

## Considered Options

- Tout passer par ntfy : rejeté pour les fiches. Un message y expire après une durée fixe, sans accusé de réception. ntfy suffit pour la première version du partage, où un raccourci Android envoie un simple lien.
- Synchroniser les deux Appareils par Tailscale, sans relais : rejeté, car ils devraient être allumés en même temps.
- Garder les Captures sur le serveur : rejeté, car il lirait tout le contenu.

## Consequences

Le relais ne peut ni chercher ni trier : le téléphone garde sa propre copie des fiches. Une clé perdue impose un nouvel appairage. Le relais sert le code de l'app, donc le chiffrement ne protège pas d'un serveur dont quelqu'un a pris le contrôle.

Le relais sert depuis plusieurs personnes : voir l'[ADR 0015](0015-shared-relay.md).

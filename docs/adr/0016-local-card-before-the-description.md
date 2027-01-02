# Publier la Fiche locale avant la description

## Status

accepted

Quand un lot confie ses Fiches au modèle distant, il publie d'abord une Fiche locale (légende, transcription, texte lu), puis demande la description. La Source est cherchable tout de suite, et le reste si le modèle ne répond pas. Une Fiche décrite, reconnue à son Énoncé `description-resume`, passe toujours devant une Fiche locale du même État observé, même plus récente.

Après un échec ou un arrêt du PC, `mnesie sync` et `mnesie serve` redemandent la description seule, sans nouvelle Capture : après 1 min, 10 min, 1 h, 6 h, puis trois fois 24 h. Ensuite la Fiche locale reste, et un nouveau partage redonne toutes les tentatives.

## Considered Options

- Relancer le lot entier : rejeté, car il relit le post chez Instagram pour une panne qui vient du modèle.
- Garder l'Envoi en cours jusqu'à la description : rejeté, car une longue panne bloquerait les Envois suivants. L'Envoi est donc `done` dès la fin de la première tentative, et la Fiche se met à jour d'elle-même.
- Écrire une file de reprises : rejeté, car les Jobs contiennent déjà tout. Un arrêt du PC n'en perd aucune.

## Consequences

Le bilan d'une Source porte `description` : `pending`, `published` ou `failed`. Un lot dont une description échoue finit `partial`, avec l'erreur et la Référence de la Fiche locale. Les états d'un Envoi ne changent pas : une app déjà installée les comprend.

Seule une Source venue du web est redemandée d'elle-même. Un fichier partagé reste confié au Provider local et ne part jamais vers le modèle. Retirer `[remote_derive]` de la configuration arrête aussi les reprises.

Depuis l'ADR 0033, un fichier partagé part aussi, et se redemande, si la personne l'a permis.

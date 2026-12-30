# Parakeet remplace Whisper pour la transcription

## Status

accepted

`parakeet-cli` transcrit les vidéos avec le Modèle Parakeet TDT 0.6B v3 de NVIDIA, dans la conversion `q8_0` de ggml-org. Whisper n'est plus utilisé. Sur onze vidéos, Parakeet lit mieux le français et les noms d'outils que Whisper `small`, en cinq à six fois moins de temps. Whisper `large-v3-turbo` lit aussi bien que lui, mais il est environ dix fois plus lent sur un processeur.

Sur un audio long, Parakeet saute des phrases ou passe à l'anglais. L'audio est donc lu par morceaux de 12 à 22 secondes, coupés au moment le plus calme. Chaque morceau déborde d'une seconde de chaque côté, et deux lectures voisines se réunissent sur leurs mots communs : sans cela, un mot coupé en deux devenait deux autres mots. Un morceau passé à l'anglais, ou presque vide alors que le son est là, est relu en morceaux de 5 à 10 secondes. Un seul `parakeet-cli` tourne à la fois.

Un texte douteux n'est jamais supprimé. Si un passage reste en anglais dans une vidéo d'une autre langue, si le texte n'a presque aucun mot courant d'une langue lue, ou s'il a moins de 1,5 mot par seconde sur un audio d'au moins 10 secondes, la Capability `transcription` est `uncertain` et dit pourquoi. L'Extraction s'appelle alors `uncertain-transcription` : elle compte moins dans la recherche, et le modèle distant la reçoit comme peu fiable.

## Considered Options

- Garder Whisper en secours : rejeté. Deux Modèles à télécharger et deux moteurs à tenir, pour un cas rare que le recoupage règle.
- Lire l'audio entier : rejeté. Une vidéo de 97 secondes y perdait près de la moitié de ses mots, et la mémoire montait à 1,4 Go au lieu de 0,8 Go.
- Ne couper que sur les silences : rejeté. Beaucoup de vidéos parlent sans pause sur un fond musical.
- Silero, un second Modèle qui repère la voix : écarté tant que la comparaison du rythme et du volume entre les morceaux suffit.

## Consequences

Parakeet lit 25 langues d'Europe : allemand, anglais, bulgare, croate, danois, espagnol, estonien, finnois, français, grec, hongrois, italien, letton, lituanien, maltais, néerlandais, polonais, portugais, roumain, russe, slovaque, slovène, suédois, tchèque et ukrainien. Une vidéo en arabe, en chinois ou en japonais n'a plus de paroles utilisables, alors que Whisper les lisait.

Limite connue : le contrôle de langue ne reconnaît pas toute lecture fausse. Sur des voix de synthèse, il signale l'arabe, le chinois et le turc, mais laisse passer le coréen et le vietnamien, que Parakeet ne lit pas. Il laisse aussi passer un grec et un finnois mal lus. Il signale parfois à tort une vidéo anglaise faite d'une liste de conseils sans mots de liaison.

Le Modèle est sous licence CC-BY-4.0, qui demande de citer NVIDIA. Il n'est ni dans le dépôt, ni dans l'AppImage. L'app, ou `scriptor --download-model`, le prend à une révision figée, reprend un téléchargement coupé et vérifie son empreinte.

Une ancienne configuration qui nomme un Modèle de Whisper utilise Parakeet et l'annonce. Le réglage `language` n'a plus d'effet : Parakeet reconnaît la langue seul. Les transcriptions déjà faites restent lisibles, car une Capture est immuable. Une Policy écrite à la main doit nommer `parakeet-cli` au lieu de `whisper-cli`.

`parakeet-cli` vient du projet whisper.cpp : le paquet nixpkgs s'appelle encore `whisper-cpp`.

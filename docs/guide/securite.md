# Qui voit tes données, et ce qui les protège

En bref : tout est sur ton PC. Le téléphone en a une copie réduite, et le relais ne transporte que des
messages qu'il ne peut pas lire. Le relais est le serveur qui garde ces messages le temps que l'autre
appareil s'allume. Aucun contenu ne part chez une IA tant que tu n'en branches pas une.

## Qui voit quoi

| Qui | Ce qu'il voit | Quand |
| --- | --- | --- |
| **Ton PC** | Tout : originaux, textes, fiches, notes | toujours |
| **Ton téléphone**, ta tablette ou ton navigateur | Les fiches, leurs textes, tes notes, les miniatures, et ce que tes assistants ont cherché et lu. Ni les vidéos, ni les fichiers d'origine | si tu le relies |
| **Le relais** | Ton adresse IP, un identifiant par appareil, la date et la taille des messages. Jamais un lien, un titre ou une fiche | si tu relies un appareil |
| **Les sites d'origine** | Une visite depuis l'adresse de ton PC, sans ton compte ni tes cookies. Une page web charge aussi ce qu'elle demande à d'autres sites | quand toi ou ton assistant gardez un lien, ou quand tu relis une page |
| **L'IA que tu branches** | La légende, les paroles, le texte et jusqu'à 40 images de chaque post, vidéo ou page. Tes notes dictées, si tu demandes à les nettoyer. Le texte de tes PDF et documents, si tu le permets. Jamais la vidéo, ni un fichier | si tu en branches une. Ce que tu gardais avant ne part que si tu le demandes, sauf les fiches qui attendaient encore leur description |
| **Ton assistant**, comme Claude Code | Ce qu'il cherche et lit dans ta bibliothèque, notes comprises. Son fournisseur le reçoit aussi | si tu l'ajoutes |
| **Hugging Face** | Un téléchargement, celui du modèle de transcription | une fois |

Mnésie n'envoie aucune statistique d'usage. La transcription, la lecture du texte à l'écran et la
recherche se font sur ton PC.

## Ce qui te protège

**Entre ton PC et tes appareils.** Chaque message est chiffré sur un appareil et déchiffré sur l'autre
(AES-256-GCM). La clé est dans le QR code, différente pour chaque appareil, et le relais ne la reçoit
pas : ne montre ce code à personne, et ne le partage pas en photo. Un message est effacé du relais dès
qu'il est reçu. Le relais du projet efface aussi, après 30 jours, ce qu'un téléphone n'est jamais venu
lire. [Ce que le relais sait](../../apps/relay/README.md#ce-que-le-relais-sait).

**L'app du PC.** Elle ne répond ni au reste du réseau, ni aux autres pages web. Sur ce PC, elle ne répond
qu'au compte Linux qui l'a lancée.

**Les contenus que tu gardes.** Une page web ou une vidéo peut être piégée. Mnésie ouvre les pages dans
un navigateur à part, sans tes comptes, qui n'a pas le droit de joindre les machines de chez toi. Les
outils qui lisent les vidéos, les images et les PDF ne voient pas tes autres fichiers, et un seul a
accès au réseau : celui qui télécharge les vidéos. Ces limites demandent Linux 5.13 au moins, et sont
complètes avec Linux 6.12. [Les outils](../security/outils-enfermes.md), [les pages web](../security/safe-web.md).

**La clé de ton IA.** Elle va dans le trousseau de ton PC, ou dans un fichier que toi seul peux lire s'il
n'y en a pas. Elle ne part que chez ton IA, et jamais en clair sur Internet. [Brancher ton IA](brancher-son-ia.md).

**Ton assistant.** Il peut chercher, lire, ajouter et modifier. Pour supprimer une fiche, ou pour ouvrir
une page web, Mnésie te pose la question à toi, et rien ne se passe sans ton accord. Les posts
Instagram, LinkedIn et YouTube s'ajoutent sans question. Une modification garde la version d'avant, et une
suppression garde l'original. La page **Assistants** des Paramètres montre ses dernières sessions : ce
qu'il a cherché, lu, ajouté et modifié. [Ses outils](claude-code.md).

**Sur Android.** L'app contient son propre code et n'est pas copiée dans les sauvegardes d'Android.

## Ce qui n'est pas protégé

- **Ton PC lui-même.** La bibliothèque n'est pas chiffrée sur le disque. Un programme que tu lances, ou
  une personne qui ouvre ta session, peut la lire. L'administrateur du PC aussi. Un
  assistant qui peut aussi lancer des commandes n'a pas besoin de Mnésie pour lire ces fichiers, ou les
  effacer.
- **Un téléphone déverrouillé.** Les fiches y sont lisibles. Retirer l'appareil depuis le PC coupe la
  suite, mais n'efface pas la copie déjà reçue. Pour l'effacer, désinstalle l'app, ou efface les données
  du site dans le navigateur.
- **L'app dans un navigateur.** Son code vient du relais. La personne qui tient ce serveur pourrait le
  changer et lire les fiches que tu y ouvres. L'app Android n'a pas cette limite.
- **Ce qui est parti.** Un contenu envoyé à une IA ou lu par un assistant suit les règles de ce service.
  Mnésie ne peut pas le reprendre.
- **Ce qu'écrit une IA.** Elle peut se tromper, et un texte piégé peut l'influencer. Les textes
  d'origine restent à côté de la fiche.
- **Une sauvegarde.** Elle contient tes contenus, les clés de tes appareils, et parfois celle de ton IA :
  [garde-la comme un mot de passe](donnees.md#sauvegarder).

## Ce que tu décides

| Question | Le plus privé | Ce que tu y perds |
| --- | --- | --- |
| Relier un téléphone ? | Non : rien ne passe par un relais | Le partage depuis Android, et la recherche PC éteint |
| Quel relais ? | [Le tien](../../apps/relay/host/README.md) | Un serveur à tenir |
| Android ou navigateur ? | L'app Android | Rien |
| Brancher une IA ? | Non, ou Ollama avec un modèle installé sur ton PC | Sans IA, les résumés et la description des images. Avec Ollama, il faut un PC assez puissant |
| Envoyer tes PDF et documents à cette IA ? | Non. Le réglage est proposé activé quand tu branches une IA | Leur résumé et leur thème |
| Nettoyer tes notes dictées ? | Non, c'est le réglage de départ | Les hésitations restent dans le texte |
| Ajouter un assistant ? | Non | La recherche et l'ajout depuis Claude Code |
| Chiffrer le disque du PC ? | Oui, dans les réglages de ton système | Rien de visible |

**Si tu perds un appareil**, retire-le dans **Paramètres**, **Appareils**, sur le PC. Il ne recevra plus rien.

**Pour quitter le relais**, lance `mnesie relay leave` dans un terminal : il efface ce qu'il garde de toi, et
tes appareils ne reçoivent plus rien. L'IA se débranche dans **Paramètres**, **IA**.

**Pour effacer un contenu** du PC, original compris, voir [Effacer pour de bon](donnees.md#effacer-pour-de-bon).

## Signaler une faille

En privé, par [ce formulaire](https://github.com/benja971/mnesie/security/advisories/new).

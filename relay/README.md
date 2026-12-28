# scriptor-relay

Le relais transmet des enveloppes chiffrées entre le laptop, qui garde les
Captures, et le téléphone. Il ne peut pas lire leur contenu. Il garde une
enveloppe jusqu'à l'accusé de réception de son destinataire, puis l'efface.

Il sert aussi les fichiers statiques de l'app du téléphone, sur la même origine
que l'API.

## Ce que le relais sait

Il voit les noms des Appareils, les dates, les tailles et les identifiants de
messages. Il garde l'empreinte des jetons, jamais les jetons. Il ne reçoit pas la
clé de chiffrement.

Il sert le code de l'app. Une personne qui contrôle le serveur pourrait donc
remplacer ce code et lire les fiches sur le téléphone. Le chiffrement protège
contre la fuite des données du relais, pas contre ce cas.

## Configuration

| Variable | Rôle | Défaut |
| --- | --- | --- |
| `SCRIPTOR_RELAY_LAPTOP_TOKEN_SHA256` | Empreinte SHA-256 du jeton du laptop, en hexadécimal | obligatoire |
| `SCRIPTOR_RELAY_LISTEN` | Adresse d'écoute | `127.0.0.1:8080`, `0.0.0.0:8080` dans l'image |
| `SCRIPTOR_RELAY_DATABASE` | Fichier SQLite | `relay.db`, `/data/relay.db` dans l'image |
| `SCRIPTOR_RELAY_MAILBOX_BYTES` | Taille maximale des messages en attente, par Appareil | 500 Mio |
| `SCRIPTOR_RELAY_APP` | Dossier des fichiers statiques de l'app | aucun |

Le relais parle HTTP. Un proxy doit fournir HTTPS.

## Appairage

Le laptop tire au hasard un jeton et une clé de 32 octets chacun. Il enregistre
l'empreinte du jeton sur le relais, puis affiche ce lien en QR code :

```text
https://<relais>/#pair=v1.<appareil>.<jeton>.<clé>
```

Le jeton et la clé sont en base64url sans remplissage. Le jeton s'utilise sous
cette forme de texte, et son empreinte se calcule sur ce texte. Un navigateur
n'envoie jamais le fragment d'une URL au serveur : la clé reste entre les deux
Appareils. L'app efface le fragment de l'historique dès qu'elle l'a lu.

Pour réinitialiser un téléphone, le laptop le révoque puis l'appaire de nouveau,
avec un autre jeton et une autre clé.

## Routes

Toutes les routes `/v1` demandent `Authorization: Bearer <jeton>`. Le laptop
s'appelle toujours `laptop`. Un identifiant contient 1 à 64 lettres ASCII,
chiffres ou tirets.

| Route | Appelant | Effet |
| --- | --- | --- |
| `GET /health` | tous, sans jeton | `200` si la base répond |
| `PUT /v1/devices/{appareil}` | laptop | Appaire. Corps : `{"token_sha256": "<hexadécimal>"}` |
| `GET /v1/devices` | laptop | Liste les Appareils et ce qui les attend |
| `DELETE /v1/devices/{appareil}` | laptop | Révoque et efface la boîte de réception |
| `PUT /v1/devices/{destinataire}/messages/{message_id}` | tous | Dépose une enveloppe |
| `GET /v1/messages?after=<seq>&wait=<secondes>` | tous | Liste ses propres messages en attente |
| `GET /v1/messages/{seq}` | tous | Lit une enveloppe |
| `DELETE /v1/messages/{seq}` | tous | Accuse réception et efface l'enveloppe |

Un téléphone n'écrit qu'au laptop.

La liste contient 100 messages au plus, du plus ancien au plus récent :

```json
{"messages": [{"seq": 12, "message_id": "0f5c…", "sender": "laptop", "size": 20480, "received_at": 1798434000}]}
```

`after` reprend après un `seq` déjà vu. `wait` garde la requête ouverte jusqu'à
l'arrivée d'un message, 50 secondes au plus.

Le dépôt répond :

| Code | Sens | Conduite |
| --- | --- | --- |
| `201` | Enregistré sur le disque | Terminé |
| `200` | Déjà reçu, même s'il est déjà acquitté | Terminé |
| `400` | Identifiant invalide, ou corps qui n'est pas une enveloppe | Ne pas renvoyer |
| `401` | Jeton inconnu ou révoqué | Appairer de nouveau |
| `404` | Destinataire inconnu | Ne pas renvoyer |
| `409` | Même `message_id`, autre contenu | Renvoyer l'enveloppe d'origine |
| `413` | Plus de 2 Mio | Ne pas renvoyer |
| `507` | Boîte pleine | Réessayer plus tard |

L'expéditeur garde les octets de l'enveloppe jusqu'à `200` ou `201`, et renvoie
les mêmes : chiffrer de nouveau changerait le nonce, donc le contenu. Le relais
reconnaît un renvoi pendant 90 jours après l'accusé de réception.

Le destinataire enregistre le contenu avant d'accuser réception.

Les erreurs ont la forme `{"error": "<code>"}`.

## Enveloppe

| Octets | Contenu |
| --- | --- |
| 0 à 3 | `SCR1` en ASCII |
| 4 à 15 | Nonce, tiré au hasard pour chaque enveloppe |
| 16 et suivants | Texte chiffré AES-256-GCM, suivi de son sceau de 16 octets |

Les données authentifiées associées sont, en UTF-8 :

```text
<expéditeur>\n<destinataire>\n<message_id>
```

Le relais ne peut donc ni attribuer une enveloppe à un autre Appareil, ni
changer son identifiant.

Vecteur de test, à reproduire dans chaque client :

- Clé : octets `00` à `1f`
- Nonce : octets `a0` à `ab`
- Données associées : `phone-1\nlaptop\nexample-1`
- Texte clair : `{"v":1,"type":"share","text":"https://www.instagram.com/reel/EXAMPLE/"}`
- Enveloppe :

```text
53435231a0a1a2a3a4a5a6a7a8a9aaab9d3a0a0f7ffa2e9d161cf7b62540e2ad18cd2b75b09b6018f97652a445891d75a60634c5800d244a28b26da67a0ee29e357a2b6601bf7751333b6e328b35ddf1f9ecc92a1f87998790df756eca2b7117a7ec741d8b46f6
```

## Messages

Le texte clair est un objet JSON en UTF-8, avec `v: 1` et un `type`. Un client
accuse réception d'un type inconnu et l'ignore. Il n'accuse pas réception d'une
enveloppe qu'il ne peut pas déchiffrer, et il signale l'erreur.

Du téléphone au laptop :

| `type` | Champs | Sens |
| --- | --- | --- |
| `share` | `text`, `shared_at` | Un reel ou une page web partagés. `text` est le texte reçu d'Android : le laptop prend le premier lien. Le `message_id` est l'identifiant de l'envoi |
| `share_part` | `share_id`, `index`, `data` | Un morceau de fichier, 1 Mio au plus, en base64. `message_id` : `<share_id>-<index>` |
| `share_file` | `name`, `mime`, `size`, `sha256`, `parts`, `shared_at` | Un PDF ou un texte partagé, 50 Mio au plus. Le `message_id` est l'identifiant de l'envoi. L'ordre d'arrivée des morceaux ne compte pas : le laptop les garde sur son disque avant d'en accuser réception, puis vérifie taille et empreinte |
| `annotate` | `share_id` ou `record_id`, `note`, `theme`, `updated_at` | Note et thème d'un envoi ou d'une fiche. Un champ absent garde sa valeur, un champ vide l'efface |
| `retry` | `share_id` | Relance un envoi en échec |
| `resync` | aucun | Redemande toute la bibliothèque |

Du laptop au téléphone :

| `type` | Champs | Sens |
| --- | --- | --- |
| `share_status` | `share_id`, `state`, `record_id`, `error`, `url`, `title`, `sent_at`, `updated_at` | État d'un envoi : `queued`, `running`, `done` ou `failed`. Chaque appareil reçoit aussi les envois des autres, sauf un lien refusé. `url` est vide pour un fichier ou un lien refusé. `title` est le nom du fichier |
| `record` | `record_id`, `updated_at`, `record` | Crée ou remplace une fiche |
| `thumbnail` | `record_id`, `updated_at`, `mime`, `data` | Miniature, en base64 |
| `record_removed` | `record_id`, `updated_at` | Retire une fiche du téléphone |
| `library` | `record_ids`, `updated_at` | Clôt un envoi complet : toute autre fiche est à retirer |

Les dates sont en RFC 3339, UTC, sauf `sent_at`, en secondes Unix. Les champs
`note`, `theme`, `record_id` et
`error` peuvent manquer. Le téléphone ignore un message plus ancien que
l'état qu'il connaît, d'après `updated_at` : l'ordre d'arrivée ne compte donc
pas.

Le lien part dès le partage, sans attendre la note : elle suit dans un
`annotate`. Un `annotate` peut donc arriver avant la fin de la capture, ou avant
son `share` si le réseau a coupé. Dans ce dernier cas, le laptop attend le
`share` avant d'en accuser réception.

Exemple :

```json
{"v": 1, "type": "share", "text": "https://www.instagram.com/reel/EXAMPLE/", "shared_at": "2026-12-28T05:00:00Z"}
```

## Côté laptop

```toml
# ~/.config/scriptor/config.toml
[relay]
url = "https://<relais>"
token_file = "/home/<nom>/.config/scriptor/relay.token"
```

- `scriptor sync` reçoit les partages, lance leur capture et tient les téléphones
  à jour. Il doit tourner en permanence, dans un service utilisateur.
- `scriptor device pair <nom>` affiche un QR code pour un téléphone, et le même
  lien à ouvrir dans un navigateur de PC. `device list` et `device revoke`
  gèrent les appareils appairés. Chacun a sa boîte, son jeton et sa clé :
  en couper un ne touche pas les autres. `scriptor phone` reste accepté.

Un partage est écrit sur le disque du laptop avant son accusé de réception. Une
capture échouée ou coupée par l'arrêt du PC est relancée après 1 minute, puis
10 minutes, avant d'être signalée en échec. Les captures passent une par une. Un
reel déjà décrit n'est pas capturé de nouveau. Les clés des téléphones restent
dans `~/.local/share/scriptor/relay/`, lisible par toi seul.

## Développement

```console
cd relay
cargo test
docker build -t scriptor-relay .
```

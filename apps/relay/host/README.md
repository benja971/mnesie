# Héberger son relais

Il faut une machine allumée en permanence avec Docker, et un nom de domaine qui y
mène, ports 80 et 443 ouverts. Un petit serveur suffit : le relais est limité à
256 Mio de mémoire et la moitié d'un processeur.

1. Récupère ce dossier et règle-le :

   ```bash
   git clone --depth 1 https://github.com/benja971/mnesie.git
   cd mnesie/apps/relay/host
   cp .env.example .env
   ```

   Dans `.env`, mets ton nom de domaine et un code, par exemple celui que donne
   `openssl rand -hex 16`. Qui a ce code peut inscrire un PC sur ton relais.

2. Démarre :

   ```bash
   docker compose up -d
   ```

   Caddy obtient le certificat HTTPS. `https://<ton domaine>` affiche l'app.

3. Sur ton PC, ouvre **Paramètres**, **Relais**, puis **Changer de relais**. Donne ton domaine et
   le code, puis relie tes appareils. Ou, dans un terminal :

   ```bash
   mnesie relay join <ton domaine> --code <code>
   mnesie sync                      # à laisser tourner
   mnesie device pair telephone     # affiche le QR code à scanner
   ```

L'APK et l'app web suivent l'adresse du QR code : ils n'ont rien d'autre à régler.

## Ensuite

- Mettre à jour : `docker compose pull && docker compose up -d`.
  Ton clone date d'avant `apps/` ? Déplace d'abord ton `.env` de `relay/host/` vers `apps/relay/host/`.
- Voir les Comptes : `docker compose exec relay mnesie-relay accounts`.
- Fermer les inscriptions : `MNESIE_RELAY_SIGNUP: closed` dans `compose.yaml`, puis
  `docker compose up -d`. Les PC déjà inscrits continuent.
- Tout arrêter et tout effacer : `docker compose down -v`.

Tu as déjà un proxy HTTPS ? Retire le service `caddy` et publie le port 8080 du
relais sur `127.0.0.1`. Le proxy doit ajouter l'adresse du client à la fin de
`X-Forwarded-For`, et laisser passer des requêtes de 60 secondes.

Changer d'adresse plus tard oblige à relier de nouveau chaque appareil. Les limites,
les durées et les autres réglages sont dans [le README du relais](../README.md). Si tu
ouvres ton relais à d'autres que tes proches, tu héberges leurs données : publie une
page qui dit qui tu es et ce que tu gardes, et donne-la à
`MNESIE_RELAY_INFORMATION_URL`.

# Héberger le site

Le site est fait de fichiers statiques. Un petit conteneur Caddy les sert sur le port 8080,
derrière Traefik, sans publier de port ni garder de journal des visites.

Une fois, sur le serveur :

1. Copie `compose.yaml` et `Caddyfile` dans un dossier, par exemple `~/volumes/mnesie-site`.
2. À côté, écris dans `.env` le domaine et le réseau Docker de Traefik :
   `SITE_DOMAIN=<domaine>` et `PROXY_NETWORK=<réseau>`. `CERT_RESOLVER` vaut `letsencrypt` par défaut.
3. Envoie une première version (ci-dessous), puis lance `docker compose up -d`.
   Traefik lit les étiquettes du conteneur et prend le domaine, sans redémarrer.

Pour changer de domaine : modifie `SITE_DOMAIN`, puis relance `docker compose up -d`. Pour que
l'ancien renvoie vers le nouveau, copie aussi `old-domain.yaml`, et ajoute d'abord dans `.env`
`OLD_DOMAIN=<ancien domaine>` et `COMPOSE_FILE=compose.yaml:old-domain.yaml`.

À chaque version, depuis un PC avec Node et l'accès SSH :

```bash
apps/site/deploy.sh <hôte ssh> volumes/mnesie-site
```

Le script construit et envoie le site dans un nouveau dossier, puis le met en ligne d'un seul
geste. Il garde les 3 dernières versions dans `files/`. Pour revenir à celle d'avant, dans
`files/` : `ln -sfn <version> next && mv -T next current`.

Relance-le après une release de Mnésie : la page Télécharger découvre les fichiers à la
construction.

## Référencement

Chaque page porte son titre, sa description et son adresse canonique. `/sitemap.xml` et
`/robots.txt` sont faits à la construction : une nouvelle page s'ajoute dans
`apps/site/src/pages/sitemap.xml.js`. Le script de mise en ligne prévient Bing par IndexNow, dont la clé est
le fichier `.txt` de `public/`. Le relais demande aux moteurs de ne pas indexer l'app web.

Pour Google, une seule fois, dans la [Search Console](https://search.google.com/search-console) :
ajouter le domaine, puis envoyer l'adresse du sitemap.

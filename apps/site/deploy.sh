#!/usr/bin/env bash
# Construit le site et le met en ligne par SSH. Usage : apps/site/deploy.sh <hôte ssh> <dossier distant>
set -euo pipefail

host=${1:?hôte ssh}
folder=${2:?dossier distant}
cd "$(dirname "$0")"

version=$(date -u +%Y%m%d-%H%M%S)-$(git rev-parse --short HEAD)
npm ci
# CI=1 : si GitHub ne répond pas, la construction échoue au lieu d'annoncer « bientôt ».
CI=1 npm run build

# Le shell distant peut être fish : il ne reçoit que du texte entre apostrophes, pour bash.
script='
  set -eu
  mkdir -p "$1/files" && cd "$1/files"
  mkdir "$2.part"
  tar -xz -C "$2.part"
  test -s "$2.part/index.html"
  chmod -R a+rX "$2.part"
  mv "$2.part" "$2"
  ln -sfn "$2" next
  mv -T next current
  ls -d 2*-* | grep -v "[.]part$" | sort -r | tail -n +4 | xargs -r rm -rf --
'
tar -C dist -cz . | ssh "$host" "bash -c '$script' deploy '$folder' '$version'"
echo "En ligne : $version"

# Prévient Bing et ceux qui s'en servent, comme DuckDuckGo. Google, lui, relit le sitemap.
key=a15281da2feb56577b0f69e7c613079d
curl -fsS -o /dev/null --json "$(node -e '
  const urls = [...fs.readFileSync("dist/sitemap.xml", "utf8").matchAll(/<loc>(.+?)<\/loc>/g)].map(([, url]) => url);
  const site = new URL(urls[0]);
  console.log(JSON.stringify({ host: site.host, key: process.argv[1], keyLocation: `${site.origin}/${process.argv[1]}.txt`, urlList: urls }));
' "$key")" https://api.indexnow.org/indexnow && echo 'Bing prévenu' || echo 'Bing non prévenu : à refaire à la prochaine mise en ligne'

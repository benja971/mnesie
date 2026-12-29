#!/usr/bin/env bash
# Construit le site et le met en ligne par SSH. Usage : site/deploy.sh <hôte ssh> <dossier distant>
set -euo pipefail

host=${1:?hôte ssh}
folder=${2:?dossier distant}
cd "$(dirname "$0")"

version=$(date -u +%Y%m%d-%H%M%S)-$(git rev-parse --short HEAD)
npm ci
# CI=1 : si GitHub ne répond pas, la construction échoue au lieu d'annoncer « bientôt ».
CI=1 npm run build

tar -C dist -cz . | ssh "$host" "$(printf 'folder=%q version=%q; ' "$folder" "$version")"'
  set -eu
  mkdir -p "$folder/files" && cd "$folder/files"
  mkdir "$version.part"
  tar -xz -C "$version.part"
  test -s "$version.part/index.html"
  chmod -R a+rX "$version.part"
  mv "$version.part" "$version"
  ln -sfn "$version" next
  mv -T next current
  ls -d 2*-* | grep -v "[.]part$" | sort -r | tail -n +4 | xargs -r rm -rf --
'
echo "En ligne : $version"

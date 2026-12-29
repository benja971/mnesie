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

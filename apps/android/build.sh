#!/usr/bin/env bash
# Construit l'APK avec les seuls outils du SDK Android : l'app n'a aucune dépendance.
# Usage : apps/android/build.sh <apk> [--debug]
# L'APK n'est pas signé. Voir apps/android/README.md.
set -euo pipefail

output=$(realpath -m "$1")
root=$(cd "$(dirname "$0")/../.." && pwd)
tools=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 -name '3[6-9]*' | sort -V | tail -1)
platform="$ANDROID_HOME/platforms/android-36/android.jar"
version=$(sed -n 's/^version = "\(.*\)"$/\1/p' "$root/apps/mnesie/Cargo.toml" | head -1)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

mkdir -p "$work/assets" "$work/java" "$work/classes" "$work/dex"
cp -r "$root/packages/interface" "$work/assets/app"
rm -r "$work/assets/app/test" "$work/assets/app/version.mjs" "$work/assets/app/sw.js"

flags=()
if [[ "${2:-}" == --debug ]]; then flags+=(--debug-mode); fi
"$tools/aapt2" compile --dir "$root/apps/android/res" -o "$work/res.zip"
"$tools/aapt2" link -I "$platform" --manifest "$root/apps/android/AndroidManifest.xml" \
  -A "$work/assets" --java "$work/java" \
  --version-code "$(($(date +%s) / 60))" --version-name "$version" \
  "${flags[@]}" -o "$work/app.apk" "$work/res.zip"
find "$root/apps/android/src" "$work/java" -name '*.java' >"$work/sources"
javac --release 17 -Xlint:all,-options -Werror -classpath "$platform" -d "$work/classes" "@$work/sources"
find "$work/classes" -name '*.class' >"$work/compiled"
"$tools/d8" --release --min-api 33 --lib "$platform" --output "$work/dex" "@$work/compiled"
(cd "$work/dex" && zip -q "$work/app.apk" classes.dex)
mkdir -p "$(dirname "$output")"
"$tools/zipalign" -f -P 16 4 "$work/app.apk" "$output"

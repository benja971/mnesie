#!/usr/bin/env bash
# Signe un APK, puis affiche l'empreinte du certificat.
# Usage : apps/android/sign.sh <magasin de clés> <fichier du mot de passe> <apk> <apk signé>
# Demande `apksigner`, dans le PATH ou dans le SDK Android.
set -euo pipefail

if ! command -v apksigner >/dev/null; then
  PATH=$(find "$ANDROID_HOME/build-tools" -mindepth 1 -maxdepth 1 -name '3[6-9]*' | sort -V | tail -1):$PATH
fi
apksigner sign --v4-signing-enabled false --ks "$1" --ks-pass "file:$2" --out "$4" "$3"
apksigner verify --print-certs "$4"

#!/usr/bin/env bash
# Essaie l'AppImage comme un visiteur : sur ce PC, puis sur d'autres distributions en conteneur.
# Usage : packaging/appimage/test.sh <AppImage>
# Demande FUSE, Docker, Xvfb, xdotool et ImageMagick, mais pas Nix.
# MNESIE_TEST_WEB=1 capture aussi une page de https://example.com.
# MNESIE_TEST_MODEL=1 télécharge aussi le Modèle de transcription.
set -euo pipefail

appimage=$(realpath "$1")
images=(ubuntu:22.04 ubuntu:24.04 ubuntu:26.04 debian:12 fedora:43 archlinux:latest)
work=$(mktemp -d)
export HOME=$work/home XDG_RUNTIME_DIR=$work/run
unset XDG_DATA_HOME XDG_CONFIG_HOME XDG_CACHE_HOME XDG_STATE_HOME
mkdir -p "$HOME" "$work/files"
mkdir -m 700 "$XDG_RUNTIME_DIR"
started=()
cleanup() {
  for pid in "${started[@]}"; do kill "$pid" 2>/dev/null || true; done
  chmod -R u+w "$work"
  rm -rf "$work"
}
trap cleanup EXIT

step() { printf '\n== %s\n' "$1"; }
fail() {
  echo "ÉCHEC : $1" >&2
  exit 1
}
until_ok() {
  local what=$1
  shift
  for _ in $(seq 60); do
    if "$@" >/dev/null 2>&1; then return; fi
    sleep 0.5
  done
  fail "$what"
}
mounted() { grep -q "$(basename "$1")" /proc/mounts; }
not() { ! "$@"; }

command=$HOME/.local/bin/mnesie

step "Installation"
"$appimage" --version
mkdir -p "$(dirname "$command")"
echo "autre programme" >"$command"
if "$appimage" --install; then fail "--install a remplacé un autre programme"; fi
grep -q "autre programme" "$command" || fail "--install a modifié un autre programme"
unlink "$command"
# Une installation d'avant le changement de nom : son lanceur part, sa bibliothèque suit.
former=$HOME/.local/bin/scriptor
former_entry=$HOME/.local/share/applications/dev.niddam.scriptor.desktop
mkdir -p "$(dirname "$former_entry")" "$HOME/.local/share/scriptor/v2"
cp "$appimage" "$former"
touch "$former_entry"
"$appimage" --install
if [[ -e $former || -e $former_entry ]]; then fail "l'ancienne installation est encore là"; fi
"$command" knowledge index rebuild >/dev/null
[[ -d $HOME/.local/share/mnesie/v2 ]] || fail "la bibliothèque n'a pas été reprise"
if [[ -e $HOME/.local/share/scriptor ]]; then fail "l'ancien dossier est encore là"; fi
grep -qx "Exec=\"$command\"" "$HOME/.local/share/applications/dev.niddam.mnesie.desktop"
"$appimage" --install
"$command" --version

step "Extraction, pour les conteneurs"
(cd "$work" && "$appimage" --appimage-extract >/dev/null)
app=$work/squashfs-root
ffmpeg=$(echo "$app"/nix/*-ffmpeg-headless-*-bin/bin/ffmpeg)

step "Capture : la commande rend la main, le Worker finit seul"
"$ffmpeg" -v error -f lavfi -i testsrc=s=640x360:d=4 -f lavfi -i sine=440:d=4 \
  -c:v libx264 -pix_fmt yuv420p -c:a aac "$work/files/video.mp4"
echo "Bonjour depuis un fichier texte" >"$work/files/note.md"
if [[ ${MNESIE_TEST_MODEL:-} == 1 ]]; then "$command" --download-model; fi
cat >"$work/capture.sh" <<'SH'
# Usage : capture.sh <commande mnesie> <Source> <Policy>
set -eu
job=$("$1" capture "$2" --policy "$3" | grep -o '"job_id":"[^"]*"' | head -1 | cut -d'"' -f4)
"$1" job wait "$job" >/tmp/mnesie-job.$$
# Sans Modèle de transcription, la capture d'une vidéo est partielle.
if ! grep -Eq '"state":"(succeeded|partial)"' /tmp/mnesie-job.$$; then
  cat /tmp/mnesie-job.$$ >&2
  exit 1
fi
capture=$(grep -o '"capture_id":"[^"]*"' /tmp/mnesie-job.$$ | head -1 | cut -d'"' -f4)
"$1" capture inspect "$capture"
SH
video=$(sh "$work/capture.sh" "$command" "$work/files/video.mp4" safe-local@1)
grep -q '"name":"frames"' <<<"$video" || fail "aucune image tirée de la vidéo"
if [[ ${MNESIE_TEST_MODEL:-} == 1 ]]; then
  grep -q '"state":"succeeded"' <<<"$(grep -o '"name":"transcription","state":"[a-z]*"' <<<"$video")" || fail "aucune transcription"
fi
if [[ ${MNESIE_TEST_WEB:-} == 1 ]]; then
  sh "$work/capture.sh" "$command" https://example.com/ safe-web@1 | grep -q firefox ||
    fail "la page web n'a pas été rendue par Firefox"
fi

Xvfb -displayfd 3 -screen 0 1280x820x24 -nolisten tcp -ac 3>"$work/display" 2>/dev/null &
started+=($!)
until_ok "Xvfb ne démarre pas" test -s "$work/display"
DISPLAY=:$(cat "$work/display")
export DISPLAY
# Assez de couleurs différentes : la page est dessinée, pas seulement son fond.
drawn() {
  import -window root "$1"
  (($(identify -format %k "$1") > 100))
}

step "Fenêtre et service local"
"$command" >"$work/window.log" 2>&1 &
window=$!
started+=("$window")
until_ok "le service local ne répond pas" curl -sf http://localhost:8420/api/library
until_ok "la fenêtre reste vide" drawn "$work/window.png"
# La fenêtre disparaît dès l'appui : xdotool ne trouve plus à qui dire que la touche est relevée.
xdotool search --onlyvisible --class dev.niddam.mnesie windowfocus --sync key ctrl+q 2>/dev/null || true
until_ok "la fenêtre ne se ferme pas" not kill -0 "$window"
until_ok "le service local tourne encore" not curl -s http://localhost:8420/
until_ok "l'AppImage est encore montée" not mounted .mount_scripto

for image in "${images[@]}"; do
  step "$image"
  docker run --rm --user 1000:1000 --network "${MNESIE_TEST_NETWORK:-bridge}" \
    -e HOME=/tmp/home -e XDG_RUNTIME_DIR=/tmp/run -e "DISPLAY=$DISPLAY" \
    -v /tmp/.X11-unix:/tmp/.X11-unix -v "$app:/app:ro" -v "$work/files:/files:ro" \
    -v "$work/capture.sh:/capture.sh:ro" --name "mnesie-test-$$" "$image" sh -euc '
      mkdir -p /tmp/home; mkdir -m 700 /tmp/run
      /app/AppRun --version
      sh /capture.sh /app/AppRun /files/video.mp4 safe-local@1 | grep -q "\"frames\""
      sh /capture.sh /app/AppRun /files/note.md safe-local@1 >/dev/null
      timeout 60 /app/AppRun || true' >"$work/container.log" 2>&1 &
  container=$!
  started+=("$container")
  shot=$work/${image//[:.]/-}.png
  sleep 3
  until_ok "$(tail -20 "$work/container.log")" drawn "$shot"
  grep "^mnesie " "$work/container.log" || fail "la commande ne marche pas"
  docker stop --time 1 "mnesie-test-$$" >/dev/null
  wait "$container" || true
  echo "commande, capture et fenêtre : bon"
done
if [[ -n ${MNESIE_SHOTS:-} ]]; then
  mkdir -p "$MNESIE_SHOTS"
  cp "$work"/*.png "$MNESIE_SHOTS"
fi

step "Désinstallation"
"$command" --uninstall
if [[ -e $command ]]; then fail "la commande est encore là"; fi
[[ -d $HOME/.local/share/mnesie ]] || fail "la bibliothèque a disparu"
echo "Tout est bon."

#!/usr/bin/env bash
# Essaie l'AppImage comme un visiteur : sur ce PC, puis sur d'autres distributions en conteneur.
# Usage : packaging/appimage/test.sh <AppImage>
# Demande FUSE, Docker, Xvfb, xdotool, ImageMagick et sudo, mais pas Nix.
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
"$command" --uninstall

# Sans ce réglage, l'app et chaque conteneur téléchargeraient le Modèle.
mkdir -p "$work/config/mnesie"
echo 'model = "essai"' >"$work/config/mnesie/config.toml"
if [[ ${MNESIE_TEST_MODEL:-} != 1 ]]; then
  mkdir -p "$HOME/.config"
  cp -r "$work/config/." "$HOME/.config"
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
open_window() {
  "$1" >"$work/window.log" 2>&1 &
  window=$!
  started+=("$window")
  until_ok "le service local ne répond pas" curl -sf http://localhost:8420/api/library
  until_ok "la fenêtre reste vide" drawn "$work/window.png"
}
close_window() {
  # La fenêtre disparaît dès l'appui : xdotool ne trouve plus à qui dire que la touche est relevée.
  xdotool search --onlyvisible --class dev.niddam.mnesie windowfocus --sync key ctrl+q 2>/dev/null || true
  until_ok "la fenêtre ne se ferme pas" not kill -0 "$window"
  until_ok "le service local tourne encore" not curl -s http://localhost:8420/
}

step "Premier lancement : Mnésie s'installe et s'ouvre"
entry=$HOME/.local/share/applications/dev.niddam.mnesie.desktop
open_window "$appimage"
[[ -x $command ]] || fail "le premier lancement n'installe pas la commande"
version=$("$command" --version | cut -d' ' -f2)
grep -qx "X-AppImage-Version=$version" "$entry" || fail "le lanceur n'a pas la version installée"
if [[ ${MNESIE_TEST_MODEL:-} == 1 ]]; then
  for _ in $(seq 600); do
    if curl -s http://localhost:8420/api/setup | grep -q '"state":"ready"'; then break; fi
    sleep 0.5
  done
  ls -l "$HOME/.local/share/mnesie/models/"*.bin || fail "l'app n'a pas téléchargé le Modèle"
fi
# Chaque compte, par un socket IPv4 puis IPv6.
answers() {
  "$@" python3 -I -c '
import http.client
for address in "127.0.0.1", "::ffff:127.0.0.1":
    service = http.client.HTTPConnection(address, 8420, timeout=10)
    service.request("GET", "/api/library", headers={"Host": "localhost:8420"})
    print(service.getresponse().status, end=" ")'
}
mine=$(answers env)
[[ $mine == "200 200 " ]] || fail "l'app refuse son propre compte : $mine"
others=$(answers sudo -n -u nobody)
[[ $others == "403 403 " ]] || fail "l'app répond à un autre compte : $others"
close_window
until_ok "l'AppImage est encore montée" not mounted "$appimage"

step "Une version plus ancienne est remplacée, une plus récente est gardée"
for other in 0.0.1 999.0.0; do
  sed -i "s/^X-AppImage-Version=.*/X-AppImage-Version=$other/" "$entry"
  open_window "$appimage"
  close_window
  found=$(sed -n 's/^X-AppImage-Version=//p' "$entry")
  expected=$version
  if [[ $other == 999.0.0 ]]; then expected=$other; fi
  [[ $found == "$expected" ]] || fail "version installée : $found au lieu de $expected"
done

step "Extraction, pour les conteneurs"
(cd "$work" && "$appimage" --appimage-extract >/dev/null)
app=$work/squashfs-root
ffmpeg=$(echo "$app"/nix/*-ffmpeg-headless-*-bin/bin/ffmpeg)

step "yt-dlp trouve les outils de l'AppImage, et non ceux du PC"
found=$(env PATH=/aucun "$(echo "$app"/nix/*-yt-dlp-*/bin/yt-dlp)" --ignore-config --js-runtimes node -v 2>&1 || true)
for tool in "exe versions: .*ffmpeg [0-9]" "exe versions: .*ffprobe [0-9]" "JS runtimes: .*node-[0-9]"; do
  grep -Eq "$tool" <<<"$found" || fail "yt-dlp ne trouve pas : $tool"
done

step "Capture : la commande rend la main, le Worker finit seul"
"$ffmpeg" -v error -f lavfi -i testsrc=s=640x360:d=4 -f lavfi -i sine=440:d=4 \
  -c:v libx264 -pix_fmt yuv420p -c:a aac "$work/files/video.mp4"
echo "Bonjour depuis un fichier texte" >"$work/files/note.md"
python3 -I - "$work/files/page.pdf" <<'PY'
import sys

text = b"BT /F1 40 Tf 50 700 Td (Bonjour depuis un PDF) Tj ET"
objects = [
    b"<</Type/Catalog/Pages 2 0 R>>",
    b"<</Type/Pages/Kids[3 0 R]/Count 1>>",
    b"<</Type/Page/Parent 2 0 R/MediaBox[0 0 612 792]/Contents 4 0 R/Resources<</Font<</F1 5 0 R>>>>>>",
    b"<</Length %d>>\nstream\n%s\nendstream" % (len(text), text),
    b"<</Type/Font/Subtype/Type1/BaseFont/Helvetica>>",
]
pdf, offsets = b"%PDF-1.4\n", b""
for number, body in enumerate(objects, 1):
    offsets += b"%010d 00000 n \n" % len(pdf)
    pdf += b"%d 0 obj\n%s\nendobj\n" % (number, body)
pdf += b"xref\n0 6\n0000000000 65535 f \n%strailer\n<</Size 6/Root 1 0 R>>\nstartxref\n%d\n%%%%EOF\n" % (
    offsets,
    len(pdf),
)
open(sys.argv[1], "wb").write(pdf)
PY
"$ffmpeg" -v error -i "$work/files/video.mp4" -frames:v 1 "$work/files/image.png"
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
read_by() { grep -q "\"name\":\"$1\",\"state\":\"succeeded\"" || fail "$1 n'a pas marché"; }
sh "$work/capture.sh" "$command" "$work/files/page.pdf" safe-local@1 | read_by pdf-text-extraction
sh "$work/capture.sh" "$command" "$work/files/image.png" safe-local@1 | read_by image-ocr
if [[ ${MNESIE_TEST_WEB:-} == 1 ]]; then
  sh "$work/capture.sh" "$command" https://example.com/ safe-web@1 | grep -q firefox ||
    fail "la page web n'a pas été rendue par Firefox"
fi

step "Fenêtre ouverte depuis le lanceur"
open_window "$command"
with_session=$HOME/.config/autostart/dev.niddam.mnesie.desktop
open_with_session() {
  curl -sf -X PUT http://localhost:8420/api/startup -H 'Origin: http://localhost:8420' \
    --json "{\"opens_with_session\":$1}"
}
open_with_session true || fail "le démarrage avec la session ne s'active pas"
grep -qx "Exec=\"$command\"" "$with_session" || fail "rien n'ouvrira la fenêtre avec la session"
open_with_session false || fail "le démarrage avec la session ne se coupe pas"
[[ ! -e $with_session ]] || fail "la fenêtre s'ouvrirait encore avec la session"
open_with_session true
close_window
until_ok "l'AppImage est encore montée" not mounted .mount_scripto

for image in "${images[@]}"; do
  step "$image"
  docker run --rm --user 1000:1000 --network "${MNESIE_TEST_NETWORK:-bridge}" \
    -e HOME=/tmp/home -e XDG_RUNTIME_DIR=/tmp/run -e "DISPLAY=$DISPLAY" \
    -v /tmp/.X11-unix:/tmp/.X11-unix -v "$app:/app:ro" -v "$work/files:/files:ro" \
    -v "$work/config:/config:ro" -e XDG_CONFIG_HOME=/config \
    -v "$work/capture.sh:/capture.sh:ro" --name "mnesie-test-$$" "$image" sh -euc '
      mkdir -p /tmp/home; mkdir -m 700 /tmp/run
      /app/AppRun --version
      sh /capture.sh /app/AppRun /files/video.mp4 safe-local@1 | grep -q "\"frames\""
      sh /capture.sh /app/AppRun /files/note.md safe-local@1 >/dev/null
      sh /capture.sh /app/AppRun /files/page.pdf safe-local@1 >/dev/null
      sh /capture.sh /app/AppRun /files/image.png safe-local@1 >/dev/null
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

step "Un téléphone relié : la synchronisation continue, fenêtre fermée"
python3 -I - "$work/relay-port" <<'PY' &
import http.server, sys, time

class Relay(http.server.BaseHTTPRequestHandler):
    def answer(self, status=201, body=b"{}"):
        self.rfile.read(int(self.headers.get("Content-Length") or 0))
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    do_POST = do_PUT = answer

    def do_GET(self):
        if self.path == "/v1/relay":
            return self.answer(200, b'{"signup":"open"}')
        if self.path == "/v1/account":
            return self.answer(200, b'{"id":"essai","created_at":0,"devices":0,"stored_bytes":0}')
        time.sleep(1)
        self.answer(200, b'{"messages":[]}')

    def log_message(self, *_):
        pass

server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Relay)
with open(sys.argv[1], "w") as port:
    port.write(str(server.server_port))
server.serve_forever()
PY
started+=($!)
until_ok "le faux relais ne démarre pas" test -s "$work/relay-port"
autostart=$HOME/.config/autostart/dev.niddam.mnesie.sync.desktop
syncing() { pgrep -f -- 'sync --background' >/dev/null; }
open_window "$command"
# Sans ce choix, l'app s'inscrirait sur le vrai relais du projet.
ask() { curl -s "http://localhost:8420$1" -H 'Origin: http://localhost:8420' "${@:2}"; }
changed=$(ask /api/relay -X PUT --json "{\"url\":\"http://127.0.0.1:$(cat "$work/relay-port")\"}")
grep -q is_old_erased <<<"$changed" || fail "le faux relais n'est pas choisi : $changed"
invited=$(ask /api/devices --json '{}')
grep -q '<svg' <<<"$invited" || fail "pas de QR code : $invited"
grep -qx "Exec=\"$command\" sync --background" "$autostart" || fail "rien ne relancera la synchronisation"
until_ok "la synchronisation ne démarre pas" syncing
close_window
sleep 3
syncing || fail "la synchronisation s'arrête avec la fenêtre"

step "Une mise à jour remplace aussi la synchronisation"
# Chaque lancement monte l'AppImage dans un nouveau dossier.
mounts() {
  for pid in $(pgrep -f -- 'sync --background'); do
    tr '\0' '\n' 2>/dev/null <"/proc/$pid/environ" | grep '^APPDIR=' || true
  done | sort -u
}
updated() { [[ -n $(mounts) && $(mounts) != "$first" ]]; }
first=$(mounts)
"$appimage" --install
until_ok "l'ancienne synchronisation tourne encore" updated

step "La synchronisation au démarrage suit la bibliothèque, pas contre l'avis de la personne"
marker=$HOME/.local/state/mnesie/sync-autostart
unlink "$autostart"
open_window "$command"
sleep 3
close_window
[[ ! -e $autostart ]] || fail "une entrée retirée exprès est revenue"
# Un autre PC reçoit la bibliothèque, sans ce dossier.
unlink "$marker"
open_window "$command"
until_ok "rien ne relancera la synchronisation après une restauration" test -s "$autostart"
close_window

step "Désinstallation"
"$command" --uninstall
[[ ! -e $with_session ]] || fail "la fenêtre s'ouvrirait avec la session"
[[ ! -e $autostart ]] || fail "la synchronisation se relancerait à l'ouverture de session"
[[ ! -e $marker ]] || fail "une réinstallation croirait l'entrée retirée exprès"
until_ok "la synchronisation tourne encore" not syncing
if [[ -e $command ]]; then fail "la commande est encore là"; fi
[[ -d $HOME/.local/share/mnesie ]] || fail "la bibliothèque a disparu"
echo "Tout est bon."

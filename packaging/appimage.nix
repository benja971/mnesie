# AppImage de Mnésie : le CLI, le service local et la fenêtre, sans Nix ni /nix/store.
# Voir l'ADR 0014.
{
  lib,
  pkgs,
  webScripts,
  mkHelpers,
  mnesie,
  desktop,
  nixpkgsRevision,
}:
let
  # Runtime officiel : il monte l'image et lance `AppRun`.
  runtime = pkgs.fetchurl {
    url = "https://github.com/AppImage/type2-runtime/releases/download/20251108/runtime-x86_64";
    hash = "sha256-L8qLRDySUQ8Ug6iD9gBhrQm0a5eLJjHIB82HOkfsJg0=";
  };
  launcher = pkgs.runCommandCC "mnesie-launcher" { buildInputs = [ pkgs.glibc.static ]; } ''
    $CC -std=c17 -O2 -Wall -Wextra -Werror -static-pie -fPIE -s ${./appimage/launcher.c} -o "$out"
  '';

  # Firefox seul : le Chromium de Playwright est « Chrome for Testing », que Google ne permet
  # pas de redistribuer. Lightpanda, facultatif, n'est pas embarqué non plus.
  browsers = pkgs.playwright-driver.selectBrowsers {
    withChromium = false;
    withChromiumHeadlessShell = false;
    withWebkit = false;
    withFfmpeg = false;
  };
  # `playwright-test` dépend de tous les navigateurs ; ses modules, d'aucun.
  playwright = pkgs.runCommand "playwright-modules" { } ''
    mkdir "$out"
    cp -r ${pkgs.playwright-test}/lib/node_modules/{playwright,playwright-core} "$out"
    chmod -R u+w "$out"
    rm "$out"/playwright{,-core}/cli.js "$out/playwright-core/lib/xdg-open"
  '';
  # Les certificats du PC s'il en a au chemin attendu par curl, sinon ceux de Mozilla.
  curl = pkgs.writeShellScriptBin "curl" ''
    if [ -z "''${SSL_CERT_FILE:-}" ] && [ ! -e /etc/ssl/certs/ca-certificates.crt ]; then
      export SSL_CERT_FILE=${pkgs.cacert}/etc/ssl/certs/ca-bundle.crt
    fi
    exec ${pkgs.curl}/bin/curl "$@"
  '';
  pageRenderer = pkgs.writeShellApplication {
    name = "mnesie-page-renderer";
    runtimeInputs = [ pkgs.nodejs-slim ];
    text = ''
      export NODE_PATH="${playwright}"
      export PLAYWRIGHT_BROWSERS_PATH="${browsers}"
      exec node ${webScripts}/page-renderer.mjs "$@"
    '';
  };
  binaryAcquirer = pkgs.writeShellApplication {
    name = "mnesie-binary-acquirer";
    runtimeInputs = [ pkgs.nodejs-slim curl ];
    text = ''
      exec node ${webScripts}/binary-acquirer.mjs "$@"
    '';
  };
  tools = [
    (mkHelpers [ pageRenderer binaryAcquirer ])
    pkgs.ffmpeg-headless
    # `parakeet-cli` : le projet whisper.cpp le livre, d'où le nom du paquet.
    pkgs.whisper-cpp
    ytDlp
    curl
    # `secret-tool` : le trousseau du système.
    pkgs.libsecret
  ];
  # YouTube demande un moteur JavaScript. Node est déjà embarqué, Deno pèserait en plus.
  # Python ferme les descripteurs avant de lancer un programme. Sans le 99, que `launcher.c`
  # explique, `yt-dlp` ne trouverait ni `ffmpeg` ni Node.
  ytDlp = (pkgs.yt-dlp.override { jsRuntime = pkgs.nodejs-slim; }).overrideAttrs (old: {
    postPatch = (old.postPatch or "") + ''
      substituteInPlace yt_dlp/utils/_utils.py --replace-fail \
        "super().__init__(args, *remaining, env=env," \
        "super().__init__(args, *remaining, close_fds=False, env=env,"
    '';
  });
  # Le binaire du paquet Nix, avec les outils ci-dessus au lieu des siens.
  command = pkgs.runCommand "mnesie-command"
    {
      nativeBuildInputs = [ pkgs.makeWrapper ];
    }
    ''
      install -Dm755 ${mnesie}/bin/.mnesie-wrapped "$out/bin/mnesie"
      # Même raison que dans `flake.nix`.
      wrapProgram "$out/bin/mnesie" --unset LD_LIBRARY_PATH --prefix PATH : ${lib.makeBinPath tools}
    '';

  licenses = pkgs.runCommand "mnesie-appimage-licenses" { } ''
    mkdir "$out"
    cp ${../LICENSE} "$out/Mnesie.txt"
    cp -r ${pkgs.spdx-license-list-data.text}/text "$out/spdx"
    {
      echo "Mnésie est sous licence MIT. Cette AppImage embarque les logiciels ci-dessous, sous"
      echo "leurs propres licences. Leurs textes sont dans le dossier spdx."
      echo
      echo "Ils viennent de nixpkgs, qui donne pour chacun sa licence, ses sources et sa recette :"
      echo "https://github.com/NixOS/nixpkgs/tree/${nixpkgsRevision}"
      echo "Pour obtenir les sources d'un paquet :"
      echo "nix build github:NixOS/nixpkgs/${nixpkgsRevision}#<paquet>.src"
      echo
      echo "Firefox est la version modifiée par Playwright, sous licence MPL 2.0 :"
      echo "https://github.com/microsoft/playwright"
      echo "yt-dlp et yt-dlp-ejs sont plus récents que dans nixpkgs :"
      echo "https://github.com/yt-dlp"
      echo "FFmpeg est compilé sous licence GPL 3 ou ultérieure."
      echo "Le Modèle de transcription, téléchargé à part, est Parakeet TDT 0.6B v3 de NVIDIA, sous"
      echo "licence CC-BY-4.0, converti par ggml-org :"
      echo "https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3"
      echo
      sed 's|^/nix/store/.\{33\}||' ${closure}/store-paths | sort -u
    } > "$out/LISEZMOI.txt"
  '';
  closure = pkgs.closureInfo { rootPaths = [ command desktop curl ]; };
in
pkgs.runCommand "mnesie-${mnesie.version}-x86_64.AppImage"
  {
    nativeBuildInputs = [ pkgs.python3 pkgs.squashfsTools ];
    passthru = { inherit closure; };
  }
  ''
    app=AppDir
    python3 -I ${./appimage/relocate.py} ${closure}/store-paths ${launcher} "$app/nix"

    install -m755 ${./appimage/AppRun} "$app/AppRun"
    mkdir "$app/bin"
    for program in ${command}/bin/mnesie ${desktop}/bin/mnesie-desktop \
      ${lib.getLib pkgs.glib}/libexec/gio-launch-desktop; do
      path=''${program#/nix/store/}
      ln -s "../nix/''${path:0:26}''${path:32}" "$app/bin/''${path##*/}"
    done
    cp ${../apps/desktop/data/dev.niddam.mnesie.desktop} "$app/dev.niddam.mnesie.desktop"
    cp ${../packages/interface/icons/icon.svg} "$app/dev.niddam.mnesie.svg"
    cp ${../packages/interface/icons/icon-512.png} "$app/.DirIcon"
    cp -r ${licenses} "$app/licenses"

    mksquashfs "$app" image.squashfs -all-root -noappend -no-progress \
      -comp zstd -Xcompression-level 19 -b 1M
    cat ${runtime} image.squashfs > "$out"
    chmod 755 "$out"
  ''

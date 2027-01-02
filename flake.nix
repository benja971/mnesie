{
  description = "Mnésie : retrouve tout ce que tu as voulu garder, en décrivant ce dont tu te souviens";

  inputs.nixpkgs.url = "github:NixOS/nixpkgs/nixos-unstable";

  outputs = { self, nixpkgs }:
    let
      system = "x86_64-linux";
      pkgs = import nixpkgs {
        inherit system;
        overlays = [ (import ./packaging/yt-dlp.nix) ];
      };
      playwrightBrowsers = pkgs.playwright-driver.selectBrowsers {
        withWebkit = false;
        withChromiumHeadlessShell = true;
      };
      lightpanda = pkgs.stdenvNoCC.mkDerivation {
        pname = "lightpanda";
        version = "0.4.1";
        src = pkgs.fetchurl {
          url = "https://github.com/lightpanda-io/browser/releases/download/0.4.1/lightpanda-x86_64-linux";
          hash = "sha256-HUCAHnLAvGGyy9PzVivPxG3nt54FaPM/aGtk8uWHYQo=";
        };
        dontUnpack = true;
        installPhase = ''
          install -Dm755 "$src" "$out/bin/lightpanda"
        '';
      };
      webScripts = pkgs.runCommand "mnesie-web-scripts" { } ''
        mkdir -p "$out"
        cp ${./apps/mnesie/scripts/page-renderer.mjs} "$out/page-renderer.mjs"
        cp ${./apps/mnesie/scripts/binary-acquirer.mjs} "$out/binary-acquirer.mjs"
        cp ${./apps/mnesie/scripts/web-safety.mjs} "$out/web-safety.mjs"
      '';
      appimage = pkgs.callPackage ./packaging/appimage.nix {
        inherit webScripts mkHelpers mnesie desktop;
        nixpkgsRevision = nixpkgs.rev;
      };
      pageRenderer = pkgs.writeShellApplication {
        name = "mnesie-page-renderer";
        runtimeInputs = [ pkgs.nodejs pkgs.curl pkgs.playwright-test playwrightBrowsers lightpanda ];
        text = ''
          export NODE_PATH="${pkgs.playwright-test}/lib/node_modules"
          export PLAYWRIGHT_BROWSERS_PATH="${playwrightBrowsers}"
          exec node ${webScripts}/page-renderer.mjs "$@"
        '';
      };
      pageRendererTest = pkgs.writeShellApplication {
        name = "mnesie-page-renderer-test";
        runtimeInputs = [ pkgs.nodejs pkgs.curl pkgs.playwright-test playwrightBrowsers lightpanda ];
        text = ''
          export NODE_PATH="${pkgs.playwright-test}/lib/node_modules"
          export PLAYWRIGHT_BROWSERS_PATH="${playwrightBrowsers}"
          export MNESIE_PAGE_RENDERER_MODULE="${webScripts}/page-renderer.mjs"
          export MNESIE_BINARY_ACQUIRER_MODULE="${webScripts}/binary-acquirer.mjs"
          exec node ${./apps/mnesie/scripts/page-renderer.test.mjs}
        '';
      };
      # À lancer à la racine du dépôt, après `cargo build`.
      appTest = pkgs.writeShellApplication {
        name = "mnesie-app-test";
        runtimeInputs = [ pkgs.nodejs pkgs.ffmpeg pkgs.qrencode ];
        text = ''
          export NODE_PATH="${pkgs.playwright-test}/lib/node_modules"
          export PLAYWRIGHT_BROWSERS_PATH="${playwrightBrowsers}"
          exec node --test --test-timeout=90000 --test-force-exit packages/interface/test/search.test.mjs packages/interface/test/app.test.mjs
        '';
      };
      binaryAcquirer = pkgs.writeShellApplication {
        name = "mnesie-binary-acquirer";
        runtimeInputs = [ pkgs.nodejs pkgs.curl ];
        text = ''
          exec node ${webScripts}/binary-acquirer.mjs "$@"
        '';
      };
      mkHelpers = webTools: pkgs.symlinkJoin {
        name = "mnesie-helpers";
        paths = webTools ++ [
          pkgs.poppler-utils
          (pkgs.tesseract.override { enableLanguages = [ "eng" "fra" "spa" ]; })
        ];
      };
      helpers = mkHelpers [ pageRenderer binaryAcquirer lightpanda ];
      cargoManifest = (pkgs.lib.importTOML ./apps/mnesie/Cargo.toml).package;
      mnesie = pkgs.rustPlatform.buildRustPackage {
        pname = cargoManifest.name;
        version = cargoManifest.version;
        src = pkgs.lib.fileset.toSource {
          root = ./.;
          fileset = pkgs.lib.fileset.unions [
            ./Cargo.toml
            ./Cargo.lock
            ./apps/mnesie/Cargo.toml
            ./apps/mnesie/src
            ./apps/mnesie/tests
            ./packages/app-version
            ./packages/interface
          ];
        };
        cargoLock.lockFile = ./Cargo.lock;
        nativeBuildInputs = [ pkgs.makeWrapper ];
        # Les tests CLI sont exécutés par la CI dans le devShell, avec les Providers réels.
        doCheck = false;
        postInstall = ''
          # Un programme qui lance Mnésie, comme Claude Code sur NixOS, peut lui léguer ses
          # bibliothèques : `ffmpeg` les chargerait à la place des siennes et ne démarrerait pas.
          wrapProgram "$out/bin/mnesie" --unset LD_LIBRARY_PATH --prefix PATH : ${
            pkgs.lib.makeBinPath [ helpers pkgs.ffmpeg pkgs.whisper-cpp pkgs.yt-dlp pkgs.curl pkgs.libsecret ]
          }
        '';
      };
      desktopManifest = (pkgs.lib.importTOML ./apps/desktop/Cargo.toml).package;
      desktopLibraries = [
        pkgs.gtk4
        pkgs.webkitgtk_6_0
        # Lecture des vidéos dans WebKitGTK : MP4 et sortie son, puis les décodeurs de FFmpeg.
        pkgs.gst_all_1.gstreamer
        pkgs.gst_all_1.gst-plugins-base
        pkgs.gst_all_1.gst-plugins-good
        pkgs.gst_all_1.gst-plugins-bad
        pkgs.gst_all_1.gst-libav
      ];
      desktop = pkgs.rustPlatform.buildRustPackage {
        pname = desktopManifest.name;
        version = desktopManifest.version;
        src = pkgs.lib.fileset.toSource {
          root = ./.;
          fileset = pkgs.lib.fileset.unions [
            ./apps/desktop/Cargo.toml
            ./apps/desktop/Cargo.lock
            ./apps/desktop/src
            ./apps/desktop/data
            ./packages/interface/icons
          ];
        };
        sourceRoot = "source/apps/desktop";
        cargoLock.lockFile = ./apps/desktop/Cargo.lock;
        nativeBuildInputs = [ pkgs.pkg-config pkgs.wrapGAppsHook4 pkgs.desktop-file-utils ];
        buildInputs = desktopLibraries;
        # Le pilote du système peut dépendre d'une glibc plus récente que celle du paquet, qui ne
        # le chargerait pas : voir l'ADR 0013. `src/main.rs` retire ces variables au navigateur.
        preFixup = ''
          gappsWrapperArgs+=(
            --set LIBGL_DRIVERS_PATH "${pkgs.mesa}/lib/dri"
            --set GBM_BACKENDS_PATH "${pkgs.mesa}/lib/gbm"
            --set __EGL_VENDOR_LIBRARY_FILENAMES "${pkgs.mesa}/share/glvnd/egl_vendor.d/50_mesa.json"
          )
        '';
        postInstall = ''
          install -Dm644 data/dev.niddam.mnesie.desktop -t "$out/share/applications"
          desktop-file-validate "$out/share/applications/dev.niddam.mnesie.desktop"
          install -Dm644 ../../packages/interface/icons/icon.svg "$out/share/icons/hicolor/scalable/apps/dev.niddam.mnesie.svg"
          install -Dm644 ../../packages/interface/icons/icon-512.png "$out/share/icons/hicolor/512x512/apps/dev.niddam.mnesie.png"
        '';
      };
      # À lancer à la racine du dépôt, après `cargo build`.
      desktopTest = pkgs.writeShellApplication {
        name = "mnesie-desktop-test";
        runtimeInputs = [
          pkgs.nodejs
          pkgs.ffmpeg
          pkgs.tesseract
          pkgs.imagemagick
          pkgs.xclip
          pkgs.dragon-drop
          pkgs.xdotool
          pkgs.openbox
          pkgs.xorg-server
          pkgs.dbus
          pkgs.procps
        ];
        text = ''
          export NODE_PATH="${pkgs.playwright-test}/lib/node_modules"
          export PLAYWRIGHT_BROWSERS_PATH="${playwrightBrowsers}"
          export FONTCONFIG_FILE="${pkgs.makeFontsConf { fontDirectories = [ pkgs.dejavu_fonts ]; }}"
          export MNESIE_DESKTOP_BIN="''${MNESIE_DESKTOP_BIN:-${desktop}/bin/mnesie-desktop}"
          exec dbus-run-session --config-file=${pkgs.dbus}/share/dbus-1/session.conf -- \
            node --test apps/desktop/test/window.test.mjs
        '';
      };
    in {
      packages.${system} = {
        default = mnesie;
        inherit mnesie desktop helpers appimage;
      };
      devShells.${system} = {
        default = pkgs.mkShell {
          buildInputs = [
            pkgs.cargo
            pkgs.rustc
            pkgs.rust-analyzer
            pkgs.clippy
            pkgs.rustfmt

            pkgs.ffmpeg
            pkgs.libsecret
            pkgs.poppler-utils
            pkgs.tesseract
            # `parakeet-cli` : le projet whisper.cpp le livre, d'où le nom du paquet.
            pkgs.whisper-cpp
            pkgs.yt-dlp
            pageRenderer
            pageRendererTest
            appTest
            pkgs.typescript
            binaryAcquirer
            pkgs.cargo-deny
            pkgs.cargo-machete
          ];
        };
        # Séparé du shell principal : GTK et WebKitGTK n'y sont téléchargés que pour la fenêtre.
        desktop = pkgs.mkShell {
          nativeBuildInputs = [
            pkgs.cargo
            pkgs.rustc
            pkgs.rust-analyzer
            pkgs.clippy
            pkgs.rustfmt
            pkgs.pkg-config
            pkgs.wrapGAppsHook4
            desktopTest
          ];
          buildInputs = desktopLibraries;
          # Deux tests ouvrent JavaScriptCore : sur deux fils à la fois, il peut s'arrêter net.
          RUST_TEST_THREADS = "1";
        };
      };
    };
}

# YouTube change souvent, et une version de quelques mois se voit refuser les vidéos
# (« HTTP Error 403 »). `yt-dlp` avance donc sans attendre le reste de nixpkgs. À retirer
# quand `flake.lock` apporte une version au moins aussi récente.
final: prev:
let
  version = "2026.12.12";
  # La version que ce `yt-dlp` demande, dans son `pyproject.toml`.
  ejsVersion = "0.9.0";
in
{
  yt-dlp = prev.yt-dlp.overrideAttrs {
    inherit version;
    src = final.fetchFromGitHub {
      owner = "yt-dlp";
      repo = "yt-dlp";
      tag = version;
      hash = "sha256-5cO2Eoym8PiAx0fk77C59Yrlk2+YcVaSwNdH7OT4Vzg=";
    };
  };
  pythonPackagesExtensions = prev.pythonPackagesExtensions ++ [
    (_: python: {
      yt-dlp-ejs = python.yt-dlp-ejs.overridePythonAttrs (old: rec {
        version = ejsVersion;
        src = final.fetchFromGitHub {
          owner = "yt-dlp";
          repo = "ejs";
          tag = version;
          hash = "sha256-FcPmzfDM+mkxAxY4+MsMjgelQdb33z81351pNeBFKaM=";
        };
        pnpmDeps = final.fetchPnpmDeps {
          inherit (old) pname;
          inherit version src;
          pnpm = final.pnpm_10;
          fetcherVersion = 3;
          hash = "sha256-95++ahL7kOLuD79jwYy4Qs7K2Ai8OCqib/0ZzN2c4+c=";
        };
      });
    })
  ];
}

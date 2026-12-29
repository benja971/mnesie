"""Copie des paquets Nix dans un dossier déplaçable.

Usage : relocate.py <store-paths> <lanceur> <destination>

Chaque chemin `/nix/store/<empreinte>-<nom>` devient `/proc/self/fd/99/<empreinte courte>-<nom>`.
Les deux ont la même longueur : les binaires se réécrivent sur place. `launcher.c` explique
ce que désigne le descripteur 99.
"""

import os
import re
import shutil
import stat
import sys
from concurrent.futures import ProcessPoolExecutor
from pathlib import Path

STORE = b"/nix/store/"
MOVED = b"/proc/self/fd/99/"
HASH_LENGTH = 32
KEPT = len(STORE) + HASH_LENGTH - len(MOVED)
REFERENCE = re.compile(re.escape(STORE) + rb"([0-9a-z]{%d})(?=-)" % HASH_LENGTH)
SUFFIX = "-relocated"
# Rien de cela ne sert à l'exécution. Les pilotes Vulkan pèsent 210 Mo, et l'AppRun choisit
# OpenGL pour la fenêtre.
UNUSED = re.compile(
    r"^(include|lib/pkgconfig|lib/cmake|share/vulkan"
    r"|share/(doc|gtk-doc|man|info|devhelp|gir-1\.0|vala|pkgconfig|aclocal|bash-completion|zsh|fish)"
    r"|lib/python3\.\d+/(test|idlelib|ensurepip|turtledemo))(/|$)"
    r"|^lib/(lib(vulkan_|teflon|VkLayer)|gstreamer-1\.0/libgstfdkaac)"
    r"|\.(a|la|prl)$"
)
# Perl sert à des outils d'aspell, Freepats à la lecture de fichiers MIDI. La licence de
# fdk-aac est incompatible avec la GPL de FFmpeg, qui lit déjà l'AAC.
UNUSED_PACKAGES = re.compile(r"^(perl|freepats|fdk-aac)-\d")
ELF_INTERPRETER = 3


def moved(name: str) -> str:
    return name[:KEPT] + name[HASH_LENGTH:]


def rewrite(content: bytes, known: frozenset[bytes]) -> bytes:
    def replace(match: re.Match[bytes]) -> bytes:
        found = match.group(1)
        return MOVED + found[:KEPT] if found in known else match.group(0)

    return REFERENCE.sub(replace, content)


def is_program(path: str, content: bytes) -> bool:
    """Un script du paquet, ou un binaire qui demande un chargeur dynamique."""
    if ".so" in os.path.basename(path):
        return False
    if content.startswith(b"#!"):
        return MOVED in content.split(b"\n", 1)[0]
    if not content.startswith(b"\x7fELF\x02\x01"):
        return False
    offset = int.from_bytes(content[32:40], "little")
    size = int.from_bytes(content[54:56], "little")
    count = int.from_bytes(content[56:58], "little")
    return any(
        int.from_bytes(content[start : start + 4], "little") == ELF_INTERPRETER
        for start in range(offset, offset + size * count, size)
    )


def copy_package(source: str, destination: str, known: frozenset[bytes]) -> list[str]:
    """Copie un paquet et renvoie ses programmes."""
    programs = []
    root = Path(destination, moved(os.path.basename(source)))

    def copy(origin: str, relative: str) -> None:
        if UNUSED.search(relative):
            return
        target = root / relative if relative else root
        mode = os.lstat(origin).st_mode
        if stat.S_ISLNK(mode):
            link = rewrite(os.fsencode(os.readlink(origin)), known)
            if link.startswith(MOVED):
                # Relatif, un lien se suit même sans le descripteur, depuis l'AppRun par exemple.
                inside = Path(destination, os.fsdecode(link[len(MOVED) :]))
                link = os.fsencode(os.path.relpath(inside, target.parent))
            target.symlink_to(os.fsdecode(link))
        elif stat.S_ISDIR(mode):
            target.mkdir()
            for entry in sorted(os.listdir(origin)):
                copy(os.path.join(origin, entry), f"{relative}/{entry}".lstrip("/"))
        else:
            content = rewrite(Path(origin).read_bytes(), known)
            target.write_bytes(content)
            target.chmod(0o755 if mode & 0o111 else 0o644)
            if mode & 0o111 and is_program(origin, content):
                programs.append(str(target))

    copy(source, "")
    return programs


def main(store_paths: str, launcher: str, destination: str) -> None:
    sources = [
        source
        for source in Path(store_paths).read_text().split()
        if not UNUSED_PACKAGES.search(os.path.basename(source)[HASH_LENGTH + 1 :])
    ]
    names = [os.path.basename(source) for source in sources]
    if len({moved(name) for name in names}) != len(names):
        raise SystemExit("deux paquets partagent la même empreinte courte")
    known = frozenset(name[:HASH_LENGTH].encode() for name in names)
    store = Path(destination)
    store.mkdir(parents=True)
    (store / ".scriptor-store").touch()
    shared = store / ".launcher"
    shutil.copy(launcher, shared)
    shared.chmod(0o755)
    with ProcessPoolExecutor() as pool:
        batches = pool.map(copy_package, sources, [destination] * len(sources), [known] * len(sources))
        programs = [program for batch in batches for program in batch]
    for program in programs:
        path = Path(program)
        path.rename(path.with_name(f".{path.name}{SUFFIX}"))
        path.hardlink_to(shared)
    print(f"{len(sources)} paquets, {len(programs)} programmes")


if __name__ == "__main__":
    main(*sys.argv[1:])

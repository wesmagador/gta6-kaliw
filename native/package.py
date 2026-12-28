"""Build the optional native folder on Windows. Never read an installed game."""
# SPDX-License-Identifier: GPL-3.0-or-later
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parent
TARGET = "x86_64-pc-windows-msvc"
TOOLS = ("hustler.exe", "hustler_game.dll", "shadermaker.exe", "packtool.exe", "vodka-native.exe")
NOTICES = {
    "LICENSE": "LICENSE",
    "CHANGELOG.md": "CHANGELOG.md",
    "docs/PC_SYSTEM.md": "docs/PC_SYSTEM.md",
    "docs/PC_RENDER.md": "docs/PC_RENDER.md",
    "CREDITS.md": "CREDITS.md",
    "NOTICE.md": "NOTICE.md",
    "README.md": "README.md",
    "THIRD-PARTY-LICENSES.txt": "THIRD-PARTY-LICENSES.txt",
    "licenses/D3D12MA.txt": "crates/larp-gpu/d3d12ma/LICENSE.txt",
    "licenses/D3D12MA-NOTICES.txt": "crates/larp-gpu/d3d12ma/NOTICES.txt",
    "licenses/libdeflate.txt": "../third-party/libdeflate-1.27/COPYING",
    "licenses/opus.txt": "../third-party/opus-1.5.2/COPYING",
    "licenses/opus-authors.txt": "../third-party/opus-1.5.2/AUTHORS",
}


def stage(release, destination):
    if destination.exists() or destination.is_symlink():
        raise FileExistsError(f"Move the old package before building again: {destination}")
    files = {name: release / name for name in TOOLS}
    files.update({name: ROOT / path for name, path in NOTICES.items()})
    destination.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=destination.parent) as scratch:
        folder = Path(scratch) / "native"
        for name, source in files.items():
            if source.is_symlink() or not source.is_file() or not source.stat().st_size:
                raise ValueError(f"Missing or invalid package input: {name}")
            target = folder / name
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_bytes(source.read_bytes())
        folder.rename(destination)


def main():
    if os.name != "nt":
        raise SystemExit("Build with the x64 Visual Studio developer shell on Windows.")
    target = ROOT / "target"
    subprocess.run(
        ["cargo", "build", "--locked", "--offline", "--release", "--target", TARGET,
         "--target-dir", str(target), "-p", "hustler-game", "-p", "hustler-shadermaker",
         "-p", "hustler-packtool", "-p", "vodka-native"],
        cwd=ROOT, check=True,
    )
    stage(target / TARGET / "release", ROOT / "dist" / "native")


if __name__ == "__main__":
    main()

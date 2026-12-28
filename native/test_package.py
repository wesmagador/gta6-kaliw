# SPDX-License-Identifier: GPL-3.0-or-later
"""Portable package checks and an optional Unix process fixture for the real native launcher."""
import os
from pathlib import Path
from shutil import copyfile
import subprocess
import sys
from tempfile import TemporaryDirectory
import unittest

import package


class Package(unittest.TestCase):
    def test_allowlist_ignores_player_files_and_interruption(self):
        with TemporaryDirectory() as tmp:
            root = Path(tmp)
            for name in (*package.TOOLS, "larp.exe", "render.pack", "save.dat", "extra.dll"):
                (root / name).write_bytes(b"fixture")
            dest = root / "dist" / "native"
            (root / "shadermaker.exe").unlink()
            with self.assertRaises(ValueError):
                package.stage(root, dest)
            self.assertFalse(dest.exists())
            (root / "shadermaker.exe").write_bytes(b"maker")
            package.stage(root, dest)
            self.assertEqual(
                {p.relative_to(dest).as_posix() for p in dest.rglob("*") if p.is_file()},
                set(package.TOOLS) | set(package.NOTICES),
            )
            with self.assertRaises(FileExistsError):
                package.stage(root, dest)


# Only the children are fixtures. Run the compiled launcher with real paths, status codes and files.
FIXTURE = r"""
import os
from pathlib import Path
import shutil
import sys

me = Path(sys.argv[0])
args = sys.argv[1:]
action = args[0]
with open("actions", "a") as log:
    print(me.name, action, file=log)
assert "LARP_PC_RENDER_SWAP" not in os.environ
assert "HUSTLER_AFTER" not in os.environ
if os.environ.get("FAIL") == action:
    sys.exit(9)
if action == "settings":
    print(os.environ.get("ADAPTER", "000000000000003b"), os.environ.get("CARD", "card1"))
elif action == "pc-program":
    assert Path(args[1]).is_file()
    shutil.copy2(me, args[2])
elif action == "make":
    assert os.environ["VODKA_NATIVE_ADAPTER"] == "000000000000003b"
    Path(args[2]).write_bytes(b"pack")
elif action == "check":
    assert Path(args[1]).read_bytes() == b"pack"
elif action == "-skipToIIS":
    assert os.environ["VODKA_NATIVE_ADAPTER"] == os.environ.get("ADAPTER", "000000000000003b")
    assert os.environ["LARP_NO_MODS"] == "1"
    assert Path(os.environ["LARP_GAME_DIR"]).name == "game & fixtures"
    assert Path(os.environ["LARP_DATA_DIR"]) == Path.cwd() / "data"
    assert Path(os.environ["LARP_CACHE_DIR"]) == Path.cwd() / "cache"
    if "VODKA_NATIVE_VALIDATE" not in os.environ:
        with open("played", "a") as output:
            print(os.environ["LARP_RESOLUTION"], file=output)
elif action not in ("fetch", "stage", "has"):
    sys.exit(2)
"""


@unittest.skipUnless(os.name == "posix" and os.getenv("NATIVE_TEST_BINARY"), "requires a Unix host build")
class Launch(unittest.TestCase):
    def test_prepare_failure_retry_and_play(self):
        with TemporaryDirectory() as tmp:
            base = Path(tmp).resolve()
            game = base / "game & fixtures"
            game.mkdir()
            for name in ("game_scarlett_master.exe", "shaders.rpf"):
                (game / name).write_bytes(b"fixture")
            exe = base / "vodka-native"
            copyfile(os.environ["NATIVE_TEST_BINARY"], exe)
            exe.chmod(0o700)
            for name in package.TOOLS:
                if name == "vodka-native.exe":
                    continue
                tool = base / name
                tool.write_text("#!" + sys.executable + "\n" + FIXTURE)
                tool.chmod(0o700)
            root = base / "VodkaContinued" / "Native"

            def run(action, *flags, success=True, **env):
                result = subprocess.run(
                    [exe, action, game, *flags],
                    env=dict(os.environ, LOCALAPPDATA=str(base), LARP_PC_RENDER_SWAP="leak",
                             HUSTLER_AFTER="leak", **env),
                    capture_output=True, text=True, timeout=20,
                )
                self.assertEqual(result.returncode == 0, success, result.stderr)

            run("plan")
            self.assertFalse(root.exists())
            run("play", success=False)
            run("prepare", "--fetch")
            first = (root / "current").read_text()
            self.assertFalse((root / "played").exists())
            for step in ("pc-program", "stage", "make", "check", "-skipToIIS"):
                run("prepare", success=False, FAIL=step)
                self.assertEqual((root / "current").read_text(), first)
            run("play", "--resolution", "1920x1080")
            run("play", success=False, CARD="card2")
            run("play", success=False, ADAPTER="invalid")
            run("play", success=False, FAIL="has")
            run("play", success=False, FAIL="-skipToIIS")
            run("play", "--nvidia", success=False)
            program = root / first.splitlines()[0] / "render.pack"
            program.write_bytes(b"oops")
            run("play", success=False)
            self.assertEqual((root / "played").read_text(), "1920x1080\n")
            run("prepare")
            run("play", ADAPTER="000000000000003c")
            self.assertEqual((root / "played").read_text(), "1920x1080\nauto\n")
            self.assertEqual((root / "actions").read_text().count(" fetch\n"), 1)
            self.assertEqual(len(list(game.iterdir())), 2)


if __name__ == "__main__":
    unittest.main()

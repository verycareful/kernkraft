# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
"""Tests for what build-skia-armv7.sh refuses before it fetches or builds
anything. Run: python3 -I scripts/test_build_skia_armv7.py

Each case runs the script on folders of its own inside the repository (ignored
by git, never the system temp directory), with a stand-in NDK that holds only
the file the script reads its revision from.
"""

import os
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "build-skia-armv7.sh")
SCRATCH = os.path.join(os.path.dirname(HERE), "local", "scratchpad-scripts")
R28C = "28.2.13676358"


class BuildSkiaArmv7(unittest.TestCase):
    def setUp(self):
        os.makedirs(SCRATCH, exist_ok=True)
        self.root = tempfile.mkdtemp(dir=SCRATCH)
        self.addCleanup(shutil.rmtree, self.root)
        self.work = os.path.join(self.root, "work")

    def ndk(self, revision):
        folder = os.path.join(self.root, "ndk")
        os.makedirs(folder, exist_ok=True)
        with open(os.path.join(folder, "source.properties"), "w", encoding="utf-8") as handle:
            handle.write(f"Pkg.Desc = Android NDK\nPkg.Revision = {revision}\n")
        return folder

    def run_script(self, ndk):
        env = dict(os.environ)
        env.pop("ANDROID_NDK", None)
        if ndk:
            env["ANDROID_NDK"] = ndk
        return subprocess.run(
            ["bash", SCRIPT, self.work], env=env, capture_output=True, text=True, check=False
        )

    def test_it_needs_an_ndk(self):
        result = self.run_script(None)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("ANDROID_NDK", result.stderr)
        self.assertFalse(os.path.exists(self.work))

    def test_another_ndk_revision_is_refused(self):
        result = self.run_script(self.ndk("27.0.1"))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("27.0.1", result.stderr)
        self.assertFalse(os.path.exists(self.work))

    def test_a_folder_that_holds_something_is_refused(self):
        os.makedirs(self.work)
        with open(os.path.join(self.work, "left-over"), "w", encoding="utf-8"):
            pass
        result = self.run_script(self.ndk(R28C))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("not empty", result.stderr)
        self.assertEqual(os.listdir(self.work), ["left-over"])


if __name__ == "__main__":
    unittest.main()

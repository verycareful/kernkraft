# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
"""Tests for fetch-skia.sh. Run: python3 -I scripts/test_fetch_skia.py

Each case copies the script into a small tree of its own inside the repository
(ignored by git, never the system temp directory), with its own list of pins,
and points it at a local folder instead of the release page, so nothing is
downloaded from the network. The expected checksums are computed here from the
bytes each case writes.
"""

import hashlib
import os
import shutil
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
SCRATCH = os.path.join(REPO, "local", "scratchpad-scripts")

TARGET = "x86_64-unknown-linux-gnu"
NAME = f"skia-binaries-0123456789abcdef0123-{TARGET}-ganesh-gl.tar.gz"
GOOD = b"the archive that was pinned"
ALTERED = b"the archive that was changed"


class FetchSkia(unittest.TestCase):
    def setUp(self):
        os.makedirs(SCRATCH, exist_ok=True)
        self.root = tempfile.mkdtemp(dir=SCRATCH)
        self.addCleanup(shutil.rmtree, self.root)
        self.script = os.path.join(self.root, "scripts", "fetch-skia.sh")
        self.release = os.path.join(self.root, "release")
        self.folder = os.path.join(self.root, "archives")
        os.makedirs(os.path.dirname(self.script))
        os.makedirs(os.path.join(self.root, "crates", "kernkraft-scene"))
        os.makedirs(self.release)
        shutil.copy(os.path.join(HERE, "fetch-skia.sh"), self.script)
        pins = os.path.join(self.root, "crates", "kernkraft-scene", "skia.sha256")
        with open(pins, "w", encoding="utf-8") as handle:
            handle.write("# a comment\n")
            handle.write(f"{hashlib.sha256(GOOD).hexdigest()}  {NAME}\n")

    def write(self, folder, data):
        os.makedirs(folder, exist_ok=True)
        with open(os.path.join(folder, NAME), "wb") as handle:
            handle.write(data)

    def run_script(self, *targets):
        env = dict(
            os.environ,
            SKIA_ARCHIVE_DIR=self.folder,
            SKIA_DOWNLOAD_BASE="file://" + self.release,
        )
        return subprocess.run(
            ["bash", self.script, *targets], env=env, capture_output=True, text=True, check=False
        )

    def installed(self):
        return sorted(os.listdir(self.folder)) if os.path.isdir(self.folder) else []

    def test_a_pinned_archive_is_installed_and_the_address_printed(self):
        self.write(self.release, GOOD)
        result = self.run_script(TARGET)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            result.stdout,
            f"SKIA_BINARIES_URL=file://{self.folder}/skia-binaries-{{key}}.tar.gz\n",
        )
        self.assertEqual(self.installed(), [NAME])
        with open(os.path.join(self.folder, NAME), "rb") as handle:
            self.assertEqual(handle.read(), GOOD)

    def test_an_altered_archive_is_deleted_and_fails(self):
        self.write(self.release, ALTERED)
        result = self.run_script(TARGET)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("checksum", result.stderr)
        self.assertEqual(result.stdout, "")
        self.assertEqual(self.installed(), [])

    def test_an_altered_file_already_in_the_folder_is_deleted_and_fails(self):
        self.write(self.release, GOOD)
        self.write(self.folder, ALTERED)
        result = self.run_script(TARGET)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("cargo clean", result.stderr)
        self.assertEqual(result.stdout, "")
        self.assertEqual(self.installed(), [])

    def test_a_file_already_in_place_is_not_downloaded_again(self):
        self.write(self.folder, GOOD)
        result = self.run_script(TARGET)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.installed(), [NAME])

    def test_a_failed_download_leaves_nothing(self):
        result = self.run_script(TARGET)
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(result.stdout, "")
        self.assertEqual(self.installed(), [])

    def test_the_armv7_archive_comes_from_this_repository(self):
        name = "skia-binaries-0123456789abcdef0123-armv7-linux-androideabi-ganesh-gl.tar.gz"
        pins = os.path.join(self.root, "crates", "kernkraft-scene", "skia.sha256")
        with open(pins, "a", encoding="utf-8") as handle:
            handle.write(f"{hashlib.sha256(GOOD).hexdigest()}  {name}\n")
        # A curl that records the address and fails, so nothing is downloaded.
        tools = os.path.join(self.root, "tools")
        asked = os.path.join(self.root, "asked")
        os.makedirs(tools)
        with open(os.path.join(tools, "curl"), "w", encoding="utf-8") as handle:
            handle.write(f'#!/usr/bin/env bash\necho "${{@: -1}}" >"{asked}"\nexit 1\n')
        os.chmod(os.path.join(tools, "curl"), 0o755)
        env = dict(
            os.environ,
            SKIA_ARCHIVE_DIR=self.folder,
            PATH=tools + os.pathsep + os.environ["PATH"],
        )
        env.pop("SKIA_DOWNLOAD_BASE", None)
        result = subprocess.run(
            ["bash", self.script, "armv7-linux-androideabi"],
            env=env,
            capture_output=True,
            text=True,
            check=False,
        )
        self.assertNotEqual(result.returncode, 0)
        with open(asked, encoding="utf-8") as handle:
            self.assertEqual(
                handle.read(),
                "https://github.com/verycareful/kernkraft/releases/download/"
                f"skia-0.159.0/{name}\n",
            )

    def test_a_target_without_a_pin_fails(self):
        self.write(self.release, GOOD)
        result = self.run_script("armv7-linux-androideabi")
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("no pin", result.stderr)
        self.assertEqual(result.stdout, "")


if __name__ == "__main__":
    unittest.main()

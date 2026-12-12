# SPDX-License-Identifier: AGPL-3.0-or-later
# Copyright (c) 2026 Sricharan Suresh (github.com/verycareful)
"""Tests for check-headers.sh. Run: python3 -I scripts/test_check_headers.py

Each case builds a small git repository under the repo's local/ directory
(ignored by git, never the system temp directory) and runs the script on it.
"""

import datetime
import os
import subprocess
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
SCRIPT = os.path.join(HERE, "check-headers.sh")
SCRATCH = os.path.join(REPO, "local", "scratchpad-scripts")

SPDX = "SPDX-License-Identifier: AGPL-3.0-or-later"
HOLDER = "Sricharan Suresh (github.com/verycareful)"
FIRST_YEAR = 2026
COPY_FORM = f"Copyright (c) YYYY {HOLDER}"


def copy_line(year: object = FIRST_YEAR) -> str:
    return f"Copyright (c) {year} {HOLDER}"


COPY = copy_line()


def header(prefix: str = "// ", suffix: str = "", year: object = FIRST_YEAR) -> str:
    return f"{prefix}{SPDX}{suffix}\n{prefix}{copy_line(year)}{suffix}\n"


def run(root: str) -> subprocess.CompletedProcess:
    env = dict(os.environ)
    # Keep git from finding the enclosing repository when the case is a plain directory.
    env["GIT_CEILING_DIRECTORIES"] = SCRATCH
    return subprocess.run(
        ["bash", SCRIPT, root], capture_output=True, text=True, env=env, check=False
    )


class CheckHeaders(unittest.TestCase):
    def setUp(self) -> None:
        os.makedirs(SCRATCH, exist_ok=True)
        self._tmp = tempfile.TemporaryDirectory(dir=SCRATCH)
        self.addCleanup(self._tmp.cleanup)
        self.root = self._tmp.name

    def write(self, name: str, text: str) -> None:
        path = os.path.join(self.root, name)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)

    def git_init(self) -> None:
        subprocess.run(["git", "init", "-q", self.root], check=True)

    def expect_fail(self, name: str) -> str:
        r = run(self.root)
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertIn(name, r.stderr)
        return r.stderr

    def test_all_headers_present_passes(self) -> None:
        self.git_init()
        self.write("a.rs", header() + "fn main() {}\n")
        self.write("crates/x/src/b.rs", header() + "\n")
        self.write("run.sh", "#!/usr/bin/env bash\n" + header("# "))
        self.write(".gitignore", header("# ") + "target\n")
        self.write("Cargo.toml", header("# ") + "[package]\n")
        self.write("ci.yml", header("# ") + "name: CI\n")
        r = run(self.root)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)
        self.assertIn("ok", r.stdout)

    def test_missing_spdx_line(self) -> None:
        self.git_init()
        self.write("a.rs", f"// {COPY}\nfn main() {{}}\n")
        self.assertIn(SPDX, self.expect_fail("a.rs"))

    def test_missing_copyright_line(self) -> None:
        self.git_init()
        self.write("a.rs", f"// {SPDX}\nfn main() {{}}\n")
        self.assertIn(COPY_FORM, self.expect_fail("a.rs"))

    def test_current_year_passes(self) -> None:
        self.git_init()
        self.write("a.rs", header(year=datetime.date.today().year))
        r = run(self.root)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_files_of_different_years_pass_together(self) -> None:
        self.git_init()
        for year in range(FIRST_YEAR, datetime.date.today().year + 1):
            self.write(f"y{year}.rs", header(year=year))
        r = run(self.root)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_future_year_fails(self) -> None:
        self.git_init()
        future = datetime.date.today().year + 1
        self.write("a.rs", header(year=future))
        self.assertIn(f"copyright year {future} is outside", self.expect_fail("a.rs"))

    def test_year_before_first_year_fails(self) -> None:
        self.git_init()
        self.write("a.rs", header(year=FIRST_YEAR - 1))
        stderr = self.expect_fail("a.rs")
        self.assertIn(f"copyright year {FIRST_YEAR - 1} is outside", stderr)

    def test_year_range_fails(self) -> None:
        self.git_init()
        self.write("a.rs", header(year=f"{FIRST_YEAR}-{FIRST_YEAR + 1}"))
        self.assertIn(COPY_FORM, self.expect_fail("a.rs"))

    def test_malformed_years_fail(self) -> None:
        for year in ["26", "02026", "", "YYYY"]:
            with self.subTest(year=year):
                case_dir = tempfile.TemporaryDirectory(dir=SCRATCH)
                self.addCleanup(case_dir.cleanup)
                self.root = case_dir.name
                self.git_init()
                self.write("a.rs", header(year=year))
                self.assertIn(COPY_FORM, self.expect_fail("a.rs"))

    def test_other_holder_does_not_count(self) -> None:
        self.git_init()
        self.write("a.rs", f"// {SPDX}\n// Copyright (c) {FIRST_YEAR} Someone Else\n")
        self.assertIn(COPY_FORM, self.expect_fail("a.rs"))

    def test_a_second_copyright_line_beneath_passes(self) -> None:
        self.git_init()
        self.write("a.rs", header() + f"// Copyright (c) {FIRST_YEAR} A Contributor\n")
        r = run(self.root)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_test_file_without_header(self) -> None:
        self.git_init()
        self.write("ok.rs", header())
        self.write("crates/x/tests/t.rs", "#[test]\nfn t() {}\n")
        self.expect_fail("crates/x/tests/t.rs")

    def test_other_kinds_without_header(self) -> None:
        # Every kind the script claims to check, as check-headers.sh lists them.
        extensions = "rs sh py yml yaml toml".split()
        names = [f"a.{ext}" for ext in extensions]
        names += [".gitignore", "sub/.gitignore"]
        for name in names:
            with self.subTest(name=name):
                case_dir = tempfile.TemporaryDirectory(dir=SCRATCH)
                self.addCleanup(case_dir.cleanup)
                self.root = case_dir.name
                self.git_init()
                self.write(name, "x\n")
                self.expect_fail(name)

    def test_generated_permission_files_are_not_checked(self) -> None:
        self.git_init()
        self.write("ok.rs", header())
        self.write("crates/x/permissions/autogenerated/commands/a.toml", "x\n")
        r = run(self.root)
        self.assertEqual(r.returncode, 0, r.stdout + r.stderr)

    def test_fixture_directories_are_checked_like_any_other(self) -> None:
        self.git_init()
        self.write("ok.rs", header())
        self.write("crates/x/tests/data/apps/a.toml", "x\n")
        self.expect_fail("crates/x/tests/data/apps/a.toml")

    def test_exemption_is_by_path_not_by_name(self) -> None:
        self.git_init()
        self.write("ok.rs", header())
        self.write("crates/x/permissions/default.toml", "x\n")
        self.expect_fail("crates/x/permissions/default.toml")
        self.write("crates/x/src/data.rs", "x\n")
        self.assertIn("crates/x/src/data.rs", run(self.root).stderr)

    def test_non_ascii_name_is_checked(self) -> None:
        self.git_init()
        self.write("ok.rs", header())
        self.write("src/ä.rs", "export {};\n")
        self.expect_fail("src/ä.rs")

    def test_non_ascii_name_with_header_passes(self) -> None:
        self.git_init()
        self.write("src/ä.rs", header())
        self.assertEqual(run(self.root).returncode, 0)

    def test_not_a_git_work_tree_fails(self) -> None:
        self.write("a.rs", header())
        r = run(self.root)
        self.assertNotEqual(r.returncode, 0)
        self.assertNotIn("ok", r.stdout)

    def test_zero_checked_files_fails(self) -> None:
        self.git_init()
        self.write("README.md", "# readme\n")
        self.write("data.json", "{}\n")
        r = run(self.root)
        self.assertEqual(r.returncode, 1, r.stdout + r.stderr)
        self.assertNotIn("ok", r.stdout)

    def test_ignored_files_are_not_checked(self) -> None:
        self.git_init()
        self.write(".gitignore", header("# ") + "skip.rs\n")
        self.write("skip.rs", "no header\n")
        self.write("a.rs", header())
        self.assertEqual(run(self.root).returncode, 0)


if __name__ == "__main__":
    unittest.main()

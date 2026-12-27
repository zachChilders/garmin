"""Host tests for swd.py that need no OpenOCD. No probe, no watch. Run with:

    python3 -m unittest discover -s tools/swd -p 'test_*.py'
"""

import contextlib
import io
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import swd


def run_main(*argv):
    """Runs the CLI with OpenOCD blocked. Returns (exit code, stderr text)."""
    err = io.StringIO()
    blocked = mock.patch("subprocess.run", side_effect=AssertionError("ran openocd"))
    with blocked, contextlib.redirect_stderr(err):
        with contextlib.redirect_stdout(io.StringIO()):
            code = swd.main(argv)
    return code, err.getvalue()


class RefusalTest(unittest.TestCase):
    def assert_refused(self, message, *argv):
        code, err = run_main(*argv)
        self.assertEqual(code, 2)
        self.assertIn(message, err)

    def test_every_command_needs_the_spare_watch_flag(self):
        self.assert_refused(swd.GUARD_FLAG, "check")
        self.assert_refused(swd.GUARD_FLAG, "ident")
        self.assert_refused(swd.GUARD_FLAG, "dump", "--out", "/nonexistent")

    def test_st_link_is_refused(self):
        for name in ("interface/stlink.cfg", "interface/st-link.cfg"):
            self.assert_refused("J-Link", "check", swd.GUARD_FLAG, "--interface", name)

    def test_a_dump_inside_the_repo_is_refused(self):
        out = str(swd.REPO_ROOT / "dumps")
        self.assert_refused("inside the repo", "dump", swd.GUARD_FLAG, "--out", out)
        self.assertFalse(Path(out).exists())

    def test_bad_ranges_are_refused(self):
        for extra in (["--start", "2"], ["--length", "6"], ["--length", "0"],
                      ["--start", "0xFFFFFFF0", "--length", "0x20"]):
            with self.subTest(extra), tempfile.TemporaryDirectory() as tmp:
                code, _ = run_main("dump", swd.GUARD_FLAG, "--out", tmp, *extra)
                self.assertEqual(code, 2)

    def test_an_existing_dump_is_not_overwritten(self):
        with tempfile.TemporaryDirectory() as tmp:
            old = Path(tmp) / "mem_0x00000000_0x00200000.bin"
            old.write_bytes(b"keep")
            self.assert_refused("overwrite", "dump", swd.GUARD_FLAG, "--out", tmp)
            self.assertEqual(old.read_bytes(), b"keep")

    def test_a_path_that_could_inject_tcl_is_refused(self):
        with self.assertRaises(swd.HarnessError):
            swd.tcl_path("/tmp/x} ; shutdown ; {")


class ReadOnlyTest(unittest.TestCase):
    def test_there_are_only_read_commands(self):
        choices = swd.build_parser()._subparsers._group_actions[0].choices
        self.assertEqual(set(choices), {"check", "ident", "dump"})

    def test_the_lock_check_comes_before_the_cpu_is_examined(self):
        args = swd.OpenOcd("interface/jlink.cfg", 100).arguments(["read"])
        order = [args.index(c) for c in (
            "kx.cpu configure -defer-examine", "init",
            "if {![swd_check]} { shutdown error }", "kx.cpu arp_examine", "read")]
        self.assertEqual(order, sorted(order))


class DecodeCpuidTest(unittest.TestCase):
    def test_names(self):
        self.assertEqual(swd.decode_cpuid(0x410FC241), "Cortex-M4")
        self.assertEqual(swd.decode_cpuid(0x411FC271), "Cortex-M7")
        self.assertIn("unknown part", swd.decode_cpuid(0x410FC601))
        self.assertIn("not an ARM core", swd.decode_cpuid(0))


if __name__ == "__main__":
    unittest.main()

"""Host tests for tools/swd/swd.py. No probe, no watch. Run with:

    python3 -m unittest discover -s tools/swd -p 'test_*.py'
"""

import contextlib
import io
import json
import struct
import tempfile
import unittest
from pathlib import Path

import swd


class FakeProbe:
    """Serves reads from a dict of word addresses and records downloads."""

    def __init__(self, memory=None, chip="STM32-TEST"):
        self.chip = chip
        self.memory = memory or {}
        self.downloads = []

    def read_words(self, addr, count):
        return [self.memory.get(addr + 4 * i, 0) for i in range(count)]

    def download(self, image, base):
        self.downloads.append((Path(image), base))


def run_main(argv):
    """Run the CLI, capturing stderr. Returns (exit code, stderr text)."""
    err = io.StringIO()
    with contextlib.redirect_stderr(err), contextlib.redirect_stdout(io.StringIO()):
        code = swd.main(argv)
    return code, err.getvalue()


class ParseWordsTest(unittest.TestCase):
    def test_hex_and_decimal_tokens(self):
        self.assertEqual(swd.parse_words("0x410FC241 16", 2), [0x410FC241, 16])

    def test_wrong_count_is_an_error(self):
        with self.assertRaises(swd.ProbeOutputError):
            swd.parse_words("0x1 0x2", 3)

    def test_unknown_token_is_an_error(self):
        # Bare hex with no 0x prefix is refused, so a format change fails loudly.
        with self.assertRaises(swd.ProbeOutputError):
            swd.parse_words("410FC241", 1)


class DecodeCpuidTest(unittest.TestCase):
    def test_cortex_m4(self):
        info = swd.decode_cpuid(0x410FC241)
        self.assertEqual(info["partno"], "0xC24")
        self.assertIn("Cortex-M4", info["guess"])

    def test_cortex_m7(self):
        info = swd.decode_cpuid(0x411FC272)
        self.assertIn("Cortex-M7", info["guess"])

    def test_non_arm_implementer(self):
        info = swd.decode_cpuid(0x00000000)
        self.assertIn("not an ARM core", info["guess"])


class DumpTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()  # under the system temp dir, outside the repo
        self.out = Path(self.tmp.name) / "dump"

    def tearDown(self):
        self.tmp.cleanup()

    def test_dump_writes_image_and_matching_manifest(self):
        memory = {0x100 + 4 * i: 0x01020304 + i for i in range(5)}
        probe = FakeProbe(memory)
        image, manifest = swd.dump_flash(probe, self.out, 0x100, 20)
        data = image.read_bytes()
        self.assertEqual(len(data), 20)
        self.assertEqual(struct.unpack("<5I", data), tuple(memory[0x100 + 4 * i] for i in range(5)))
        info = json.loads(manifest.read_text())
        self.assertEqual(info["length"], 20)
        self.assertEqual(info["start"], "0x00000100")
        self.assertEqual(len(info["sha256"]), 64)

    def test_dump_refuses_to_overwrite(self):
        swd.dump_flash(FakeProbe(), self.out, 0, 8)
        with self.assertRaises(swd.HarnessError):
            swd.dump_flash(FakeProbe(), self.out, 0, 8)

    def test_dump_refuses_a_directory_inside_the_repo(self):
        inside = swd.REPO_ROOT / "target" / "should-not-happen"
        with self.assertRaises(swd.HarnessError):
            swd.dump_flash(FakeProbe(), inside, 0, 4)
        self.assertFalse(inside.exists())

    def test_dump_requires_word_alignment(self):
        with self.assertRaises(swd.HarnessError):
            swd.dump_flash(FakeProbe(), self.out, 0, 6)


class GuardTest(unittest.TestCase):
    def test_every_probe_command_refuses_without_the_guard_flag(self):
        for argv in (
            ["ident", "--chip", "X"],
            ["dump", "--chip", "X", "--out", "/tmp/x"],
            ["flash", "--chip", "X", "--image", "/tmp/x.bin", "--base", "0"],
            ["recover", "--chip", "X", "--manifest", "/tmp/x.json"],
            ["detect"],
        ):
            code, err = run_main(argv)
            self.assertEqual(code, 2, argv)
            self.assertIn("--i-have-a-spare-watch", err)

    def test_flash_refuses_without_the_c_p2_5b_gate(self):
        code, err = run_main(
            ["flash", "--i-have-a-spare-watch", "--chip", "X",
             "--image", "/tmp/x.bin", "--base", "0"]
        )
        self.assertEqual(code, 2)
        self.assertIn("--i-have-c-p2-5b-cleared", err)

    def test_recover_refuses_without_the_c_p2_5b_gate(self):
        code, err = run_main(
            ["recover", "--i-have-a-spare-watch", "--chip", "X", "--manifest", "/tmp/x.json"]
        )
        self.assertEqual(code, 2)
        self.assertIn("--i-have-c-p2-5b-cleared", err)

    def test_placeholder_chip_is_refused(self):
        code, err = run_main(["ident", "--i-have-a-spare-watch"])
        self.assertEqual(code, 2)
        self.assertIn("--chip", err)

    def test_flash_has_no_default_base(self):
        with self.assertRaises(SystemExit), contextlib.redirect_stderr(io.StringIO()):
            swd.build_parser().parse_args(
                ["flash", "--i-have-a-spare-watch", "--i-have-c-p2-5b-cleared",
                 "--chip", "X", "--image", "/tmp/x.bin"]
            )


class RecoverTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.out = Path(self.tmp.name) / "dump"

    def tearDown(self):
        self.tmp.cleanup()

    def test_recover_checks_sha256_before_flashing(self):
        image, manifest = swd.dump_flash(FakeProbe({0: 0xAABBCCDD}), self.out, 0, 4)
        image.write_bytes(b"\x00\x00\x00\x00")  # tamper with the dump
        probe = FakeProbe()
        original = swd.Probe
        swd.Probe = lambda chip, binary=None: probe
        try:
            with self.assertRaisesRegex(swd.HarnessError, "sha256"):
                swd.cmd_recover(_ns(manifest=str(manifest), chip="X",
                                    i_have_a_spare_watch=True,
                                    i_have_c_p2_5b_cleared=True))
        finally:
            swd.Probe = original
        self.assertEqual(probe.downloads, [])

    def test_recover_writes_the_dump_at_its_recorded_base(self):
        image, manifest = swd.dump_flash(FakeProbe({0x200: 1}), self.out, 0x200, 4)
        probe = FakeProbe()
        original = swd.Probe
        swd.Probe = lambda chip, binary=None: probe
        try:
            with contextlib.redirect_stdout(io.StringIO()):
                swd.cmd_recover(_ns(manifest=str(manifest), chip="X",
                                    i_have_a_spare_watch=True,
                                    i_have_c_p2_5b_cleared=True))
        finally:
            swd.Probe = original
        self.assertEqual(probe.downloads, [(image.resolve(), 0x200)])


def fcf_image(fsec, base=0x400):
    """A 16-byte FCF image at `base` with FSEC at 0x40C. Other bytes are 0xFF."""
    data = bytearray(b"\xff" * 16)
    data[swd.FSEC_ADDR - base] = fsec
    return bytes(data)


# Open setting: SEC=0b10 (unsecure), MEEN=0b01 (mass erase on), KEYEN=0b10 (key on).
SAFE_FSEC = 0x92


class FcfTest(unittest.TestCase):
    def test_image_outside_the_fcf_is_not_checked(self):
        self.assertIn("does not cover", swd.check_fcf(0x1000, b"\x00" * 16))

    def test_safe_fsec_is_accepted(self):
        self.assertIn("unsecured", swd.check_fcf(0x400, fcf_image(SAFE_FSEC)))

    def test_erased_fsec_is_refused(self):
        # 0xFF is what an erased FCF reads as: secured, so refuse it.
        with self.assertRaisesRegex(swd.FcfError, "SEC would secure"):
            swd.check_fcf(0x400, fcf_image(0xFF))

    def test_secured_sec_field_is_refused(self):
        with self.assertRaisesRegex(swd.FcfError, "SEC would secure"):
            swd.check_fcf(0x400, fcf_image(0x90))

    def test_disabled_mass_erase_is_refused(self):
        # MEEN = 0b10 disables mass erase.
        with self.assertRaisesRegex(swd.FcfError, "MEEN"):
            swd.check_fcf(0x400, fcf_image(0xA2))

    def test_backdoor_key_off_is_a_warning_not_a_refusal(self):
        status = swd.check_fcf(0x400, fcf_image(0x12))
        self.assertIn("warning", status)
        self.assertIn("backdoor key", status)

    def test_standard_unsecured_0xfe_is_accepted(self):
        # 0xFE: SEC unsecured, mass erase enabled, backdoor key off (warning only).
        status = swd.check_fcf(0x400, fcf_image(0xFE))
        self.assertIn("unsecured and mass-erasable", status)
        self.assertIn("warning", status)

    def test_partial_coverage_without_fsec_is_refused(self):
        # Covers 0x400-0x407 only: FSEC cannot be verified.
        with self.assertRaisesRegex(swd.FcfError, "cannot verify"):
            swd.check_fcf(0x400, b"\xff" * 8)

    def test_override_allows_a_refused_fsec(self):
        status = swd.check_fcf(0x400, fcf_image(0xFF), override=True)
        self.assertIn("overridden", status)

    def test_flash_cli_refuses_an_erased_fsec_before_probing(self):
        with tempfile.TemporaryDirectory() as tmp:
            image = Path(tmp) / "fcf.bin"
            image.write_bytes(fcf_image(0xFF))
            called = []
            original = swd.Probe
            swd.Probe = lambda *a, **k: called.append(a) or FakeProbe()
            try:
                code, err = run_main(
                    ["flash", "--i-have-a-spare-watch", "--i-have-c-p2-5b-cleared",
                     "--chip", "X", "--image", str(image), "--base", "0x400"]
                )
            finally:
                swd.Probe = original
        self.assertEqual(code, 2)
        self.assertIn("refusing", err)
        self.assertEqual(called, [])

    def test_flash_cli_writes_when_fsec_is_safe(self):
        with tempfile.TemporaryDirectory() as tmp:
            image = Path(tmp) / "fcf.bin"
            image.write_bytes(fcf_image(SAFE_FSEC))
            probe = FakeProbe()
            original = swd.Probe
            swd.Probe = lambda *a, **k: probe
            try:
                code, _ = run_main(
                    ["flash", "--i-have-a-spare-watch", "--i-have-c-p2-5b-cleared",
                     "--chip", "X", "--image", str(image), "--base", "0x400"]
                )
            finally:
                swd.Probe = original
        self.assertEqual(code, 0)
        self.assertEqual(len(probe.downloads), 1)


def _ns(**kwargs):
    import argparse

    defaults = {"i_understand_fcf_may_lock_the_chip": False}
    defaults.update(kwargs)
    return argparse.Namespace(**defaults)


if __name__ == "__main__":
    unittest.main()

"""End-to-end tests: swd.py, the real OpenOCD, and a simulated Kinetis debug port.

No probe, no watch. Skipped when `openocd` is not installed. Run with:

    python3 -m unittest discover -s tools/swd -p 'test_*.py'
"""

import contextlib
import hashlib
import io
import json
import random
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest import mock

import swd
from fake_kinetis import FakeKinetis

FLASH = random.Random(245).randbytes(4096)


@unittest.skipUnless(shutil.which("openocd"), "openocd is not installed")
class OpenOcdTest(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.tmp = Path(tmp.name)
        jtag = mock.patch.object(swd.OpenOcd, "transport", "jtag")
        jtag.start()
        self.addCleanup(jtag.stop)

    def run_tool(self, chip, command, *extra):
        """Runs the CLI against `chip`. Returns (exit code, stdout, stderr)."""
        interface = self.tmp / "fake.cfg"
        interface.write_text(
            "adapter driver remote_bitbang\n"
            "remote_bitbang host 127.0.0.1\n"
            f"remote_bitbang port {chip.port}\n"
        )
        chip.start()
        self.addCleanup(chip.close)
        out, err = io.StringIO(), io.StringIO()
        with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
            code = swd.main(
                [command, swd.GUARD_FLAG, "--interface", str(interface), *extra]
            )
        self.assert_nothing_written(chip)
        return code, out.getvalue(), err.getvalue()

    def assert_nothing_written(self, chip):
        """No MDM-AP write (mass erase lives there), and no write below the
        Cortex-M debug registers, so none to flash, RAM or peripherals."""
        self.assertEqual(chip.mdm_writes, [])
        self.assertEqual([hex(a) for a in chip.memory_writes if a < 0xE0000000], [])

    def test_check_reports_unlocked_without_touching_memory(self):
        chip = FakeKinetis(FLASH)
        code, out, err = self.run_tool(chip, "check")
        self.assertEqual(code, 0, err)
        self.assertIn("UNLOCKED", out)
        self.assertEqual(chip.memory_reads + chip.memory_writes, [])

    def test_a_locked_chip_stops_every_command_before_memory(self):
        for command in ("check", "ident", "dump"):
            with self.subTest(command):
                chip = FakeKinetis(FLASH, mdm_status=0x36)
                extra = ["--out", str(self.tmp / "d")] if command == "dump" else []
                code, _, err = self.run_tool(chip, command, *extra)
                self.assertEqual(code, 2)
                self.assertIn("LOCKED", err)
                self.assertEqual(chip.memory_reads + chip.memory_writes, [])

    def test_another_chip_is_refused(self):
        chip = FakeKinetis(FLASH, mdm_id=0)
        code, _, err = self.run_tool(chip, "ident")
        self.assertEqual(code, 2)
        self.assertIn("expected 0x001c0000", err)
        self.assertEqual(chip.memory_reads, [])

    def test_flash_not_ready_is_refused(self):
        code, _, err = self.run_tool(FakeKinetis(FLASH, mdm_status=0x30), "ident")
        self.assertEqual(code, 2)
        self.assertIn("not reliable", err)

    def test_ident_reads_the_registers(self):
        code, out, err = self.run_tool(FakeKinetis(FLASH), "ident")
        self.assertEqual(code, 0, err)
        info = json.loads(out)
        self.assertEqual(int(info["cpuid"], 0), 0x410FC241)
        self.assertEqual(int(info["sim_sdid"], 0), 0x12345678)
        self.assertEqual(int(info["ftfe_fsec"], 0), 0xFE)
        self.assertEqual(info["core"], "Cortex-M4")

    def test_dump_matches_the_flash_byte_for_byte(self):
        chip = FakeKinetis(FLASH)
        out_dir = self.tmp / "my dumps"
        code, _, err = self.run_tool(
            chip, "dump", "--out", str(out_dir), "--start", "0x100", "--length", "0xc00"
        )
        self.assertEqual(code, 0, err)
        image = out_dir / "mem_0x00000100_0x00000C00.bin"
        self.assertEqual(image.read_bytes(), FLASH[0x100:0xD00])
        info = json.loads(image.with_suffix(".json").read_text())
        self.assertEqual(info["sha256"], hashlib.sha256(FLASH[0x100:0xD00]).hexdigest())
        self.assertEqual(len(list(out_dir.iterdir())), 2)

    def test_reads_that_differ_are_refused(self):
        chip = FakeKinetis(FLASH, flaky=True)
        out_dir = self.tmp / "d"
        code, _, err = self.run_tool(
            chip, "dump", "--out", str(out_dir), "--length", "0x40"
        )
        self.assertEqual(code, 2)
        self.assertIn("two reads differ", err)
        self.assertEqual(list(out_dir.glob("*.bin")), [])


if __name__ == "__main__":
    unittest.main()

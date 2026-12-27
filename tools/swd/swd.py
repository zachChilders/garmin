#!/usr/bin/env python3
"""Owner-run SWD harness for the spare Forerunner 245 (P3-5, checkpoint C0b).

UNVERIFIED ON HARDWARE. Agents never run this file against a watch. It wraps the
probe-rs command-line tool. The probe-rs flags and output format used here were
written without running probe-rs, so the owner checks them first (see README.md).

Subcommands:
  detect   list probes (no target access beyond enumeration)
  ident    read CPUID and print a core guess
  dump     read internal flash to a file outside the repo, with a sha256 manifest
  flash    write an image to flash (needs the C-P2-5b gate flag)
  recover  write a saved dump back to flash after checking its sha256 (C-P2-5b gate)

Every subcommand refuses to run unless --i-have-a-spare-watch is passed.
Every subcommand that writes flash also needs --i-have-c-p2-5b-cleared.

SAFETY: flash and recover also run check_fcf() on the image. If the image covers the
Kinetis Flash Configuration Field (0x400-0x40F), the FSEC byte at 0x40C is read, and
the write is refused when it would secure the device or disable mass erase. Either can
lock the SWD port permanently. Backdoor-key off is only a warning. FSEC 0xFE, the
standard unsecured value, is accepted. The bit meanings are recalled from the Kinetis
manual and are UNVERIFIED against the datasheet for this part.
--i-understand-fcf-may-lock-the-chip bypasses the refusal only.
"""

import argparse
import datetime
import hashlib
import json
import os
import re
import struct
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
GUARD_FLAG = "--i-have-a-spare-watch"
GATE_FLAG = "--i-have-c-p2-5b-cleared"
PLACEHOLDER_CHIP = "UNKNOWN-SET-BY-OWNER"

# CPUID, the ARMv7-M Cortex-M system control block register.
CPUID_ADDR = 0xE000ED00

# Internal flash default for dump: the length in crates/fw/memory.x. That length is
# an assumption, not a measured value. The owner can pass --length to override it.
DEFAULT_FLASH_START = 0x0
DEFAULT_FLASH_LEN = 0x4D8000

# Words per probe-rs read call (4 KiB chunks).
CHUNK_WORDS = 1024

HEX_OR_DEC = re.compile(r"^(0x[0-9a-fA-F]+|[0-9]+)$")


class HarnessError(Exception):
    """A refusal or a failed step. Printed to stderr; the process exits 2."""


class ProbeOutputError(HarnessError):
    """probe-rs printed something the parser does not recognise."""


class FcfError(HarnessError):
    """A write would change the Kinetis flash configuration field unsafely."""


# Kinetis Flash Configuration Field: 0x400-0x40F. FSEC is the byte at 0x40C.
# Bit meanings are recalled from the Kinetis manual, not checked against this part.
FCF_START = 0x400
FCF_END = 0x410
FSEC_ADDR = 0x40C
UNSECURED = 0b10  # SEC, MEEN and KEYEN all use this value for the open setting


def check_fcf(base, image, override=False):
    """Refuse an image whose FSEC byte would lock the chip.

    `image` is the bytes to be written at `base`. Returns a short status string.
    Raises FcfError when the write would secure the device or disable mass erase.
    Backdoor-key off is reported as a warning only: it does not lock SWD by itself,
    and the standard unsecured value 0xFE has it off. `override` only skips the
    refusal, not the check.
    """
    end = base + len(image)
    if end <= FCF_START or base >= FCF_END:
        return "image does not cover the flash configuration field"
    if not (base <= FSEC_ADDR < end):
        raise FcfError(
            "image covers part of the flash configuration field but not FSEC (0x40C); "
            "cannot verify it"
        )
    fsec = image[FSEC_ADDR - base]
    hard = []
    if fsec & 0b11 != UNSECURED:
        hard.append("SEC would secure the device")
    if (fsec >> 4) & 0b11 == UNSECURED:
        hard.append("MEEN would disable mass erase")
    warnings = []
    if (fsec >> 6) & 0b11 != UNSECURED:
        warnings.append("backdoor key is off (warning only; does not lock SWD by itself)")
    if not hard:
        status = f"FSEC 0x{fsec:02X} leaves the chip unsecured and mass-erasable"
        if warnings:
            status += "; warning: " + "; ".join(warnings)
        return status
    message = f"FSEC 0x{fsec:02X}: " + "; ".join(hard)
    if override:
        return message + " (overridden by --i-understand-fcf-may-lock-the-chip)"
    raise FcfError(message + "; refusing (permanent SWD lockout risk)")


def parse_words(text, count):
    """Parse the 32-bit words from `probe-rs read` output.

    Accepts whitespace-separated tokens, each `0x` hex or decimal. Any other token
    is an error, so an unexpected output format fails loudly instead of silently
    producing a wrong dump.
    """
    tokens = text.split()
    for tok in tokens:
        if not HEX_OR_DEC.match(tok):
            raise ProbeOutputError(f"unrecognised probe-rs output token: {tok!r}")
    values = [int(tok, 0) & 0xFFFFFFFF for tok in tokens]
    if len(values) != count:
        raise ProbeOutputError(f"expected {count} words, got {len(values)}")
    return values


def decode_cpuid(value):
    """Split a CPUID value into its fields and guess the core."""
    implementer = (value >> 24) & 0xFF
    variant = (value >> 20) & 0xF
    partno = (value >> 4) & 0xFFF
    revision = value & 0xF
    if implementer != 0x41:
        guess = "not an ARM core (implementer != 0x41)"
    elif partno == 0xC24:
        guess = "Cortex-M4 (CPUID 0x410FC24x)"
    elif partno == 0xC27:
        guess = "Cortex-M7 (CPUID 0x411FC27x)"
    else:
        guess = f"unknown part 0x{partno:03X}"
    return {
        "cpuid": f"0x{value:08X}",
        "implementer": f"0x{implementer:02X}",
        "variant": variant,
        "partno": f"0x{partno:03X}",
        "revision": revision,
        "guess": guess,
    }


def check_outside_repo(path):
    """Refuse a path inside the repo, so dumps of watch flash never get committed."""
    resolved = Path(path).expanduser().resolve()
    try:
        resolved.relative_to(REPO_ROOT)
    except ValueError:
        return resolved
    raise HarnessError(
        f"refusing: {resolved} is inside the repo; write dumps outside {REPO_ROOT}"
    )


def check_guard(args, needs_gate):
    """Refuse before any probe access unless the required flags were passed."""
    if not getattr(args, "i_have_a_spare_watch", False):
        raise HarnessError(f"refusing: pass {GUARD_FLAG} to run this on the spare watch")
    if needs_gate and not getattr(args, "i_have_c_p2_5b_cleared", False):
        raise HarnessError(
            f"refusing: flash writes need {GATE_FLAG} (C-P2-5b must be confirmed first)"
        )
    chip = getattr(args, "chip", None)
    if chip is None or chip == PLACEHOLDER_CHIP:
        raise HarnessError("refusing: set --chip to the identified part (C0b)")


class Probe:
    """Thin wrapper over the probe-rs CLI. Tests replace this class."""

    def __init__(self, chip, binary=None):
        self.chip = chip
        self.binary = binary or os.environ.get("PROBE_RS", "probe-rs")

    def _run(self, args):
        try:
            result = subprocess.run(
                [self.binary, *args], capture_output=True, text=True, check=False
            )
        except FileNotFoundError as err:
            raise HarnessError(f"probe-rs not found ({self.binary}); see README") from err
        if result.returncode != 0:
            raise HarnessError(f"probe-rs failed ({result.returncode}): {result.stderr.strip()}")
        return result.stdout

    def list_probes(self):
        return self._run(["list"])

    def read_words(self, addr, count):
        out = self._run(
            ["read", "--chip", self.chip, "b32", f"0x{addr:08X}", str(count)]
        )
        return parse_words(out, count)

    def download(self, image, base):
        self._run(
            [
                "download",
                "--chip", self.chip,
                "--binary-format", "bin",
                "--base-address", f"0x{base:08X}",
                str(image),
            ]
        )


def cmd_detect(args):
    if not args.i_have_a_spare_watch:
        raise HarnessError(f"refusing: pass {GUARD_FLAG} to run this on the spare watch")
    print(Probe(None).list_probes(), end="")
    return 0


def cmd_ident(args):
    check_guard(args, needs_gate=False)
    (value,) = Probe(args.chip).read_words(CPUID_ADDR, 1)
    info = decode_cpuid(value)
    print(json.dumps(info, indent=2))
    return 0


def dump_flash(probe, out_dir, start, length):
    """Read `length` bytes from `start` into out_dir and write a sha256 manifest."""
    if length % 4 or start % 4:
        raise HarnessError("start and length must be multiples of 4")
    out_dir = check_outside_repo(out_dir)
    out_dir.mkdir(parents=True, exist_ok=True)
    stem = f"flash_0x{start:08X}_0x{length:08X}"
    image = out_dir / f"{stem}.bin"
    manifest = out_dir / f"{stem}.json"
    if image.exists() or manifest.exists():
        raise HarnessError(f"refusing to overwrite {image}")
    digest = hashlib.sha256()
    with open(image, "wb") as fh:
        remaining = length // 4
        addr = start
        while remaining:
            count = min(CHUNK_WORDS, remaining)
            words = probe.read_words(addr, count)
            data = struct.pack(f"<{count}I", *words)
            fh.write(data)
            digest.update(data)
            addr += count * 4
            remaining -= count
    info = {
        "chip": probe.chip,
        "start": f"0x{start:08X}",
        "length": length,
        "sha256": digest.hexdigest(),
        "utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "note": "UNVERIFIED ON HARDWARE; C0b dump. Keep outside the repo.",
    }
    manifest.write_text(json.dumps(info, indent=2) + "\n")
    return image, manifest


def cmd_dump(args):
    check_guard(args, needs_gate=False)
    image, manifest = dump_flash(Probe(args.chip), args.out, args.start, args.length)
    print(f"wrote {image}\nwrote {manifest}")
    return 0


def cmd_flash(args):
    check_guard(args, needs_gate=True)
    image = Path(args.image).expanduser().resolve()
    if not image.is_file():
        raise HarnessError(f"no such image: {image}")
    status = check_fcf(args.base, image.read_bytes(), args.i_understand_fcf_may_lock_the_chip)
    Probe(args.chip).download(image, args.base)
    print(f"fcf: {status}\nflashed {image} at base 0x{args.base:08X}")
    return 0


def cmd_recover(args):
    check_guard(args, needs_gate=True)
    manifest = Path(args.manifest).expanduser().resolve()
    info = json.loads(manifest.read_text())
    image = manifest.with_suffix(".bin")
    data = image.read_bytes()
    digest = hashlib.sha256(data).hexdigest()
    if digest != info["sha256"]:
        raise HarnessError("refusing: dump sha256 does not match its manifest")
    base = int(info["start"], 16)
    status = check_fcf(base, data, args.i_understand_fcf_may_lock_the_chip)
    Probe(args.chip).download(image, base)
    print(f"fcf: {status}\nrestored {image} at base 0x{base:08X}")
    return 0


def build_parser():
    parser = argparse.ArgumentParser(
        description="Owner-run SWD harness (UNVERIFIED ON HARDWARE). Spare watch only."
    )
    sub = parser.add_subparsers(dest="cmd", required=True)

    def common(p, chip=True):
        p.add_argument(GUARD_FLAG, dest="i_have_a_spare_watch", action="store_true")
        if chip:
            p.add_argument("--chip", default=PLACEHOLDER_CHIP)

    p = sub.add_parser("detect", help="list probes")
    common(p, chip=False)
    p.add_argument("--chip", default=None)
    p.set_defaults(func=cmd_detect)

    p = sub.add_parser("ident", help="read CPUID and guess the core")
    common(p)
    p.set_defaults(func=cmd_ident)

    p = sub.add_parser("dump", help="dump internal flash to a directory outside the repo")
    common(p)
    p.add_argument("--out", required=True, help="output dir, outside the repo")
    p.add_argument("--start", type=lambda s: int(s, 0), default=DEFAULT_FLASH_START)
    p.add_argument("--length", type=lambda s: int(s, 0), default=DEFAULT_FLASH_LEN)
    p.set_defaults(func=cmd_dump)

    p = sub.add_parser("flash", help="write an image (needs C-P2-5b gate)")
    common(p)
    p.add_argument(GATE_FLAG, dest="i_have_c_p2_5b_cleared", action="store_true")
    p.add_argument(
        "--i-understand-fcf-may-lock-the-chip",
        dest="i_understand_fcf_may_lock_the_chip",
        action="store_true",
        help="bypass the FSEC check only; a refused FSEC can lock SWD permanently",
    )
    p.add_argument("--image", required=True)
    p.add_argument("--base", required=True, type=lambda s: int(s, 0),
                   help="load base; no default, the 0x0 base is suspect until C-P2-5b")
    p.set_defaults(func=cmd_flash)

    p = sub.add_parser("recover", help="write a saved dump back (needs C-P2-5b gate)")
    common(p)
    p.add_argument(GATE_FLAG, dest="i_have_c_p2_5b_cleared", action="store_true")
    p.add_argument(
        "--i-understand-fcf-may-lock-the-chip",
        dest="i_understand_fcf_may_lock_the_chip",
        action="store_true",
        help="bypass the FSEC check only; a refused FSEC can lock SWD permanently",
    )
    p.add_argument("--manifest", required=True, help="the .json written by dump")
    p.set_defaults(func=cmd_recover)
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        return args.func(args)
    except HarnessError as err:
        print(f"swd: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())

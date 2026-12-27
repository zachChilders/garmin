#!/usr/bin/env python3
"""Read-only SWD harness for a spare Forerunner 245 (checkpoint C0b).

UNVERIFIED ON HARDWARE. Tested with the real OpenOCD against a simulated Kinetis
debug port (test_openocd.py), never against a chip. Agents never run it on a watch.

Subcommands:
  check   read the debug port's lock status; does not touch the CPU or memory
  ident   check, then read CPUID, the chip ID and the flash security byte
  dump    check, then read a memory range twice, compare, and write a manifest

SAFETY: there is no command that writes, erases, resets or halts. On a locked
Kinetis the only general unlock is a mass erase, which destroys the firmware, so
`ident` and `dump` stop at a locked chip before they touch the CPU.
"""

import argparse
import datetime
import hashlib
import json
import os
import re
import subprocess
import sys
from pathlib import Path

REPO_ROOT = Path(__file__).resolve().parents[2]
GUARD_FLAG = "--i-have-a-spare-watch"
DEFAULT_INTERFACE = "interface/jlink.cfg"

# K28F internal flash: 2 MB at 0. The chip in this watch is not confirmed.
DEFAULT_START = 0x0
DEFAULT_LENGTH = 0x200000
# A low clock is kinder to hand-soldered wires. `dump` accepts --speed.
DEFAULT_SPEED_KHZ = 100

# Kinetis MDM-AP (access port 1).
MDM_ID_KINETIS_K = 0x001C0000
MDM_FLASH_READY = 1 << 1
MDM_SECURED = 1 << 2
# The secured bit is also set briefly around a reset, so it is read repeatedly.
STATUS_READS = 8

# Registers read by `ident`: (name, OpenOCD read command).
IDENT_REGISTERS = (
    ("cpuid", "read_memory 0xE000ED00 32 1"),
    ("sim_sdid", "read_memory 0x40048024 32 1"),
    ("ftfe_fsec", "read_memory 0x40020002 8 1"),
)

# Lock check, run after `init` with CPU examination deferred: only the debug
# port and the MDM-AP have been accessed when it decides.
CHECK_TCL = f"""
proc swd_check {{}} {{
    set id [string trim [capture {{kx.dap apreg 1 0xfc}}]]
    echo "SWD id $id"
    if {{$id != {MDM_ID_KINETIS_K}}} {{ echo "SWD verdict not-kinetis"; return 0 }}
    set verdict unlocked
    for {{set i 0}} {{$i < {STATUS_READS}}} {{incr i}} {{
        set status [string trim [capture {{kx.dap apreg 1 0x00}}]]
        echo "SWD status $status"
        if {{$status & {MDM_SECURED}}} {{
            set verdict locked
        }} elseif {{!($status & {MDM_FLASH_READY}) && $verdict ne "locked"}} {{
            set verdict not-ready
        }}
        sleep 20
    }}
    echo "SWD verdict $verdict"
    return [expr {{$verdict eq "unlocked"}}]
}}
"""


class HarnessError(Exception):
    """A refusal or a failed step. Printed to stderr; the process exits 2."""


def decode_cpuid(value):
    """Name the core from a CPUID value."""
    if (value >> 24) & 0xFF != 0x41:
        return "not an ARM core (implementer != 0x41)"
    partno = (value >> 4) & 0xFFF
    return {0xC24: "Cortex-M4", 0xC27: "Cortex-M7"}.get(
        partno, f"unknown part 0x{partno:03X}"
    )


def check_outside_repo(path):
    """Refuse a path inside the repo, so dumps of watch flash never get committed."""
    resolved = Path(path).expanduser().resolve()
    if resolved == REPO_ROOT or REPO_ROOT in resolved.parents:
        raise HarnessError(
            f"refusing: {resolved} is inside the repo; write dumps outside {REPO_ROOT}"
        )
    return resolved


def tcl_path(path):
    """Quote a path for Tcl. Refuses characters that braces do not protect."""
    text = str(path)
    if any(c in text for c in "{}\\\n"):
        raise HarnessError(f"refusing: unsupported character in path {text!r}")
    return "{" + text + "}"


def check_interface(interface):
    """Refuse ST-Link and other high-level adapters: they cannot read the MDM-AP."""
    if re.search(r"st-?link|hla", interface, re.IGNORECASE):
        raise HarnessError(
            f"refusing: {interface} may not reach the Kinetis lock status; "
            "use a J-Link or CMSIS-DAP probe"
        )


class OpenOcd:
    """Runs one OpenOCD session: lock check first, then `actions` if unlocked."""

    transport = "swd"  # the tests use jtag: OpenOCD's test adapter has no SWD

    def __init__(self, interface, speed):
        check_interface(interface)
        self.interface = interface
        self.speed = speed
        self.binary = os.environ.get("OPENOCD", "openocd")

    def arguments(self, actions=()):
        commands = [
            # No servers: nothing else can attach and issue commands.
            "gdb_port disabled; telnet_port disabled; tcl_port disabled",
            f"source [find {tcl_path(self.interface)}]",
            f"transport select {self.transport}",
            "source [find target/kx.cfg]",
            f"adapter speed {self.speed}",
            "kx.cpu configure -defer-examine",
            CHECK_TCL,
            "init",
            "if {![swd_check]} { shutdown error }",
        ]
        if actions:
            commands += ["kx.cpu arp_examine", *actions]
        commands += ['echo "SWD done"', "shutdown"]
        return [arg for command in commands for arg in ("-c", command)]

    def run(self, actions=()):
        """Returns `{name: [values]}` from the session's `SWD` lines."""
        try:
            result = subprocess.run(
                [self.binary, *self.arguments(actions)],
                capture_output=True, text=True, check=False,
            )
        except FileNotFoundError as err:
            raise HarnessError(f"openocd not found ({self.binary}); see README") from err
        log = result.stdout + result.stderr
        found = {}
        for name, value in re.findall(r"^SWD (\S+) ?(.*)$", log, re.MULTILINE):
            found.setdefault(name, []).append(value.strip())
        verdict = found.get("verdict", [None])[0]
        if verdict == "locked":
            raise HarnessError(
                "the chip reports LOCKED. Stop: its flash cannot be read over SWD, and "
                "a mass erase would destroy the firmware. Do not run any unlock or "
                "erase command, and do not connect with SEGGER's own software.\n"
                f"MDM-AP status reads: {' '.join(found.get('status', []))}"
            )
        if verdict == "not-kinetis":
            raise HarnessError(
                f"the MDM-AP ID is {found['id'][0]}, expected 0x{MDM_ID_KINETIS_K:08x} "
                "(Kinetis K). Either the wiring is wrong or this is another chip"
            )
        if verdict == "not-ready":
            raise HarnessError(
                "the flash did not report ready on every read, so the lock status is "
                f"not reliable. Status reads: {' '.join(found['status'])}"
            )
        if verdict != "unlocked" or result.returncode != 0 or "done" not in found:
            raise HarnessError(f"openocd failed ({result.returncode}):\n{log.strip()}")
        for line in log.splitlines():
            if "VTarget" in line:
                print(line)
        return found


def cmd_check(args):
    found = OpenOcd(args.interface, args.speed).run()
    print(f"UNLOCKED: MDM-AP status {found['status'][-1]} on {STATUS_READS} reads")
    return 0


def cmd_ident(args):
    actions = [f'echo "SWD {name} [{read}]"' for name, read in IDENT_REGISTERS]
    found = OpenOcd(args.interface, args.speed).run(actions)
    info = {name: found[name][0] for name, _ in IDENT_REGISTERS}
    info["core"] = decode_cpuid(int(info["cpuid"], 0))
    print(json.dumps(info, indent=2))
    return 0


def file_sha256(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def cmd_dump(args):
    if args.start % 4 or args.length % 4 or args.start < 0 or args.length <= 0:
        raise HarnessError("start and length must be positive multiples of 4")
    if args.start + args.length > 1 << 32:
        raise HarnessError("the range runs past the 32-bit address space")
    out_dir = check_outside_repo(args.out)
    out_dir.mkdir(parents=True, exist_ok=True)
    stem = f"mem_0x{args.start:08X}_0x{args.length:08X}"
    image = out_dir / f"{stem}.bin"
    manifest = out_dir / f"{stem}.json"
    passes = [out_dir / f"{stem}.pass{n}" for n in (1, 2)]
    for path in (image, manifest, *passes):
        if path.exists():
            raise HarnessError(f"refusing to overwrite {path}")

    probe = OpenOcd(args.interface, args.speed)
    actions = [
        f"dump_image {tcl_path(p)} 0x{args.start:08X} 0x{args.length:X}" for p in passes
    ]
    print(f"reading 0x{args.length:X} bytes twice at {args.speed} kHz ...", flush=True)
    found = probe.run(actions)

    for path in passes:
        if not path.is_file() or path.stat().st_size != args.length:
            raise HarnessError(f"incomplete read: {path}")
    digests = [file_sha256(path) for path in passes]
    if digests[0] != digests[1]:
        raise HarnessError(
            f"the two reads differ; both are kept in {out_dir}. Check the wiring or "
            "lower --speed. If only a few bytes differ, the watch may be writing there"
        )
    passes[0].rename(image)
    passes[1].unlink()
    info = {
        "start": f"0x{args.start:08X}",
        "length": args.length,
        "sha256": digests[0],
        "reads_compared": 2,
        "mdm_status": found["status"][-1],
        "utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "note": "C0b dump. Keep outside the repo.",
    }
    manifest.write_text(json.dumps(info, indent=2) + "\n")
    print(f"wrote {image}\nwrote {manifest}")
    return 0


def positive_int(text):
    value = int(text, 0)
    if value <= 0:
        raise argparse.ArgumentTypeError("must be positive")
    return value


def build_parser():
    parser = argparse.ArgumentParser(
        description="Read-only SWD harness (UNVERIFIED ON HARDWARE). Spare watch only."
    )
    sub = parser.add_subparsers(dest="cmd", required=True)

    def command(name, func, text):
        p = sub.add_parser(name, help=text)
        p.add_argument(GUARD_FLAG, dest="spare", action="store_true")
        p.add_argument("--interface", default=DEFAULT_INTERFACE,
                       help="OpenOCD interface script (default: %(default)s)")
        p.add_argument("--speed", type=positive_int, default=DEFAULT_SPEED_KHZ,
                       help="SWD clock in kHz (default: %(default)s)")
        p.set_defaults(func=func)
        return p

    command("check", cmd_check, "read the lock status only")
    command("ident", cmd_ident, "read the chip identity registers")
    p = command("dump", cmd_dump, "read a memory range twice and compare")
    p.add_argument("--out", required=True, help="output directory, outside the repo")
    p.add_argument("--start", type=lambda s: int(s, 0), default=DEFAULT_START)
    p.add_argument("--length", type=lambda s: int(s, 0), default=DEFAULT_LENGTH)
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        if not args.spare:
            raise HarnessError(f"refusing: pass {GUARD_FLAG} to run this on a spare watch")
        return args.func(args)
    except HarnessError as err:
        print(f"swd: {err}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())

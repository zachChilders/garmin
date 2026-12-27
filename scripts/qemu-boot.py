#!/usr/bin/env python3
"""Boots `fw` and `fw-bringup` in QEMU and checks that they start.

Usage: scripts/qemu-boot.py <directory with the two ELF files>

The board is `mps2-an386`: a generic Cortex-M4 with memory at 0x0 and
0x20000000. The 0x02bd image is linked at 0x3000 (C1, #43), and this script
checks that the reset handler lands inside that image. The board is NOT the
watch's chip. A pass says nothing about the loader, clocks, timing,
peripherals or flash security. The app image has no Kinetis FCF. That field
lives in the bootloader, so this script does not check it.

Build `fw-bringup` with `DEFMT_LOG=info`, or defmt compiles the banner and heartbeats
out and nothing reaches RTT (see crates/fw/README.md).

Needs `qemu-system-arm`, `nm` and `defmt-print` on PATH. UNVERIFIED ON HARDWARE.
"""

import json
import re
import socket
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

TIMEOUT_S = 20
# The 0x02bd image base (C1). Keep in step with crates/fw/memory.x and xtask.
IMAGE_BASE = 0x3000
IMAGE_END = 0x4DB000  # 0x3000 + the stock 0x4d8000-byte region
HEARTBEATS = 3


class BootError(Exception):
    pass


VECTOR_BYTES = 0x400  # 256 words: the Cortex-M vector table at the image base.


def vector_table(elf):
    """The first `VECTOR_BYTES` of the image at `IMAGE_BASE`, from the ELF's PT_LOAD
    segments (ELF32, little-endian, as the Thumb build produces)."""
    data = Path(elf).read_bytes()
    if data[:4] != b"\x7fELF" or data[4] != 1 or data[5] != 1:
        raise BootError("not a little-endian ELF32 file")
    phoff = struct.unpack_from("<I", data, 0x1C)[0]
    phentsize, phnum = struct.unpack_from("<HH", data, 0x2A)
    for i in range(phnum):
        p_type, p_offset, _vaddr, p_paddr, p_filesz = struct.unpack_from(
            "<5I", data, phoff + i * phentsize
        )
        if p_type == 1 and p_paddr <= IMAGE_BASE < p_paddr + p_filesz:
            start = p_offset + (IMAGE_BASE - p_paddr)
            table = data[start : start + VECTOR_BYTES]
            if len(table) != VECTOR_BYTES:
                raise BootError("the vector table is cut short in the ELF")
            return table
    raise BootError(f"no loadable segment covers the image base 0x{IMAGE_BASE:x}")


def symbols(elf):
    """Returns `(address, size, name)` for each symbol with a size."""
    out = subprocess.run(
        ["nm", "-S", str(elf)], check=True, capture_output=True, text=True
    ).stdout
    rows = (line.split() for line in out.splitlines())
    return [(int(r[0], 16), int(r[1], 16), r[3]) for r in rows if len(r) == 4]


class Qemu:
    """A QEMU process running `elf`, controlled over QMP."""

    def __init__(self, elf, tmp):
        self.tmp = Path(tmp)
        self.log = self.tmp / "qemu.log"
        sock = self.tmp / "qmp.sock"
        # The core resets through the vector table at 0x0. The image is linked at
        # 0x3000 and QEMU does not move it there, so a copy of the image's own
        # vector table goes to 0x0. This stands in for the bootloader's handoff
        # (the real one is checkpoint C-P2-2, not confirmed). UNVERIFIED ON HARDWARE.
        vectors = self.tmp / "vectors.bin"
        vectors.write_bytes(vector_table(elf))
        # -icount slows the emulated clock, so the 1 KiB RTT buffer does not
        # wrap over the banner before it is read.
        # The GDB stub reads the core's private peripherals (SCB), which pmemsave
        # cannot see. A free port is taken first, then handed to QEMU.
        probe = socket.socket()
        probe.bind(("127.0.0.1", 0))
        self.gdb_port = probe.getsockname()[1]
        probe.close()
        self.proc = subprocess.Popen(
            ["qemu-system-arm", "-M", "mps2-an386", "-kernel", str(elf)]
            + ["-device", f"loader,file={vectors},addr=0"]
            + ["-gdb", f"tcp:127.0.0.1:{self.gdb_port}"]
            + ["-icount", "shift=6", "-display", "none", "-serial", "null"]
            + ["-monitor", "none", "-qmp", f"unix:{sock},server=on,wait=off"]
            + ["-d", "int,guest_errors,unimp", "-D", str(self.log)]
        )
        try:
            self._connect(sock)
        except BaseException:
            self.close()
            raise

    def _connect(self, sock):
        deadline = time.monotonic() + 10
        while True:
            conn = socket.socket(socket.AF_UNIX)
            try:
                conn.connect(str(sock))
                break
            except OSError:
                conn.close()
                if self.proc.poll() is not None or time.monotonic() > deadline:
                    raise BootError("QEMU did not start")
                time.sleep(0.05)
        conn.settimeout(10)
        self.io = conn.makefile("rw")
        self.io.readline()  # greeting
        self.command("qmp_capabilities")

    def command(self, name, **arguments):
        self.io.write(json.dumps({"execute": name, "arguments": arguments}) + "\n")
        self.io.flush()
        while True:
            line = self.io.readline()
            if not line:
                raise BootError("QEMU exited")
            reply = json.loads(line)
            if "error" in reply:
                raise BootError(f"QMP {name}: {reply['error']}")
            if "return" in reply:
                return reply["return"]

    def memory(self, address, size):
        path = self.tmp / "memory.bin"
        self.command("pmemsave", val=address, size=size, filename=str(path))
        return path.read_bytes()

    def gdb_read(self, address, size):
        """Reads memory through QEMU's GDB stub (remote protocol `m` packet).

        Unlike `pmemsave`, this reaches the core's private peripherals, such as the
        SCB at 0xE000E000, so it is the way to read VTOR."""
        if not hasattr(self, "gdb"):
            self.gdb = self._connect_gdb()
        payload = f"m{address:x},{size:x}"
        checksum = sum(payload.encode()) % 256
        self.gdb.sendall(f"${payload}#{checksum:02x}".encode())
        buf = b""
        while True:
            chunk = self.gdb.recv(256)
            if not chunk:
                raise BootError("GDB stub closed the connection")
            buf += chunk
            start = buf.find(b"$")
            end = buf.find(b"#", start) if start >= 0 else -1
            if end >= 0 and len(buf) >= end + 3:
                self.gdb.sendall(b"+")
                reply = buf[start + 1 : end].decode()
                break
        if reply.startswith("E") or len(reply) != 2 * size:
            raise BootError(f"GDB read of 0x{address:x} failed: {reply!r}")
        return bytes.fromhex(reply)

    def _connect_gdb(self):
        deadline = time.monotonic() + 10
        while True:
            conn = socket.socket()
            try:
                conn.connect(("127.0.0.1", self.gdb_port))
                conn.settimeout(10)
                return conn
            except OSError:
                conn.close()
                if self.proc.poll() is not None or time.monotonic() > deadline:
                    raise BootError("QEMU GDB stub did not accept a connection")
                time.sleep(0.05)

    def pc(self):
        text = self.command(
            "human-monitor-command", **{"command-line": "info registers"}
        )
        return int(re.search(r"R15=([0-9a-f]{8})", text).group(1), 16)

    def check_no_exception(self):
        log = self.log.read_text() if self.log.exists() else ""
        bad = [l for l in log.splitlines() if l and not l.startswith("Loaded reset")]
        if bad:
            raise BootError("QEMU reported a fault:\n  " + "\n  ".join(bad[:10]))

    def close(self):
        self.proc.kill()
        self.proc.wait()


VTOR_ADDR = 0xE000ED08  # System Control Block: vector table offset register.


def check_vtor(qemu):
    """VTOR must be the image base, so exceptions use the image's own table (set-vtor)."""
    (vtor,) = struct.unpack("<I", qemu.gdb_read(VTOR_ADDR, 4))
    if vtor != IMAGE_BASE:
        raise BootError(f"VTOR is 0x{vtor:x}, expected 0x{IMAGE_BASE:x}")
    return f"VTOR 0x{vtor:x}"


def check_base(elf):
    """The reset handler must sit inside the image at 0x3000 (C1)."""
    reset = next((a for a, _, n in symbols(elf) if n == "Reset"), None)
    if reset is None:
        raise BootError("no Reset symbol in the ELF")
    if not IMAGE_BASE <= reset < IMAGE_END:
        raise BootError(
            f"Reset at 0x{reset:x} is outside the image 0x{IMAGE_BASE:x}..0x{IMAGE_END:x}"
        )
    return f"Reset at 0x{reset:x}"


def read_log(qemu, elf, rtt):
    """Decodes what the firmware has written to RTT up channel 0 so far."""
    block = qemu.memory(rtt, 48)
    if not block.startswith(b"SEGGER RTT"):
        return ""
    _name, buffer, size, write = struct.unpack_from("<4I", block, 24)
    if not 0 < write <= size:
        return ""
    data = qemu.memory(buffer, write)
    return subprocess.run(
        ["defmt-print", "-e", str(elf)], input=data, check=True, capture_output=True
    ).stdout.decode()


def check_fw(qemu, elf):
    """`fw` must be asleep in `main`, not in a panic or fault handler."""
    time.sleep(1)
    pc = qemu.pc()
    where = [n for a, size, n in symbols(elf) if (a & ~1) <= pc < (a & ~1) + size]
    if not any("main" in name for name in where):
        raise BootError(f"PC 0x{pc:x} is in {where or 'no known function'}, not main")
    return f"idle in main (PC 0x{pc:x})"


def check_bringup(qemu, elf):
    """`fw-bringup` must log its banner, then consecutive heartbeats."""
    rtt = next((a for a, _, n in symbols(elf) if n == "_SEGGER_RTT"), None)
    if rtt is None:
        raise BootError("no _SEGGER_RTT symbol: built without `logging`?")
    want = [str(n) for n in range(1, HEARTBEATS + 1)]
    deadline = time.monotonic() + TIMEOUT_S
    while True:
        qemu.check_no_exception()
        log = read_log(qemu, elf, rtt)
        beats = re.findall(r"heartbeat (\d+)", log)
        if "fr245 bring-up: version" in log and beats[:HEARTBEATS] == want:
            return f"banner and {len(beats)} heartbeats"
        if time.monotonic() > deadline:
            raise BootError(f"no banner and heartbeats in {TIMEOUT_S} s; log: {log!r}")
        time.sleep(0.5)


def main():
    if len(sys.argv) != 2:
        sys.exit(__doc__)
    failed = False
    for name, check in (("fw", check_fw), ("fw-bringup", check_bringup)):
        elf = Path(sys.argv[1]) / name
        try:
            if not elf.is_file():
                raise BootError(f"{elf} is not built")
            base = check_base(elf)
            with tempfile.TemporaryDirectory() as tmp:
                qemu = Qemu(elf, tmp)
                try:
                    result = check(qemu, elf)
                    vtor = check_vtor(qemu)
                    qemu.check_no_exception()
                finally:
                    qemu.close()
            print(f"PASS {name}: {result}; {base}; {vtor}")
        except BootError as error:
            failed = True
            print(f"FAIL {name}: {error}")
    sys.exit(failed)


if __name__ == "__main__":
    main()

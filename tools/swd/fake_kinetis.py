"""A simulated Kinetis debug port for OpenOCD's `remote_bitbang` adapter.

It models what the harness needs: a JTAG debug port, a memory access port (AP 0)
and the Kinetis MDM-AP (AP 1). It follows the public ADIv5 framing and OpenOCD's
Kinetis driver. It is not evidence about the real watch.

It speaks JTAG because OpenOCD 0.12's `remote_bitbang` has no SWD. Everything above
the wire (access ports, lock check, memory reads) is the same for both.

Every access is recorded, so tests can assert what was NOT done.
"""

import socket
import threading

# JTAG TAP: state -> (next state if TMS=0, next state if TMS=1).
TAP = {
    "reset": ("idle", "reset"),
    "idle": ("idle", "select-dr"),
    "select-dr": ("capture-dr", "select-ir"),
    "capture-dr": ("shift-dr", "exit1-dr"),
    "shift-dr": ("shift-dr", "exit1-dr"),
    "exit1-dr": ("pause-dr", "update-dr"),
    "pause-dr": ("pause-dr", "exit2-dr"),
    "exit2-dr": ("shift-dr", "update-dr"),
    "update-dr": ("idle", "select-dr"),
    "select-ir": ("capture-ir", "reset"),
    "capture-ir": ("shift-ir", "exit1-ir"),
    "shift-ir": ("shift-ir", "exit1-ir"),
    "exit1-ir": ("pause-ir", "update-ir"),
    "pause-ir": ("pause-ir", "exit2-ir"),
    "exit2-ir": ("shift-ir", "update-ir"),
    "update-ir": ("idle", "select-dr"),
}
IDCODE, DPACC, APACC, BYPASS = 0b1110, 0b1010, 0b1011, 0b1111
ACK_OK = 0b010


class FakeKinetis(threading.Thread):
    def __init__(self, flash=b"", mdm_status=0x32, mdm_id=0x001C0000, flaky=False):
        super().__init__(daemon=True)
        self.flash = flash
        self.mdm_status = mdm_status
        self.mdm_id = mdm_id
        self.flaky = flaky  # the first flash word changes on every read
        self.registers = {
            0xE000ED00: 0x410FC241,  # CPUID
            0x40048024: 0x12345678,  # SIM_SDID, an arbitrary value
            0x40020000: 0x00FE0000,  # FTFE: FSEC is byte 2
        }
        self.memory_reads = []
        self.memory_writes = []
        self.mdm_writes = []
        self.flash_reads_at_0 = 0
        self.select = self.ctrl = self.csw = self.tar = 0
        self.result = 0  # value of the last read, captured by the next scan
        self.state, self.ir = "reset", IDCODE
        self.shift, self.length = 0, 1
        self.server = socket.create_server(("127.0.0.1", 0))
        self.port = self.server.getsockname()[1]

    # Adapter side: one character per pin change.
    def run(self):
        try:
            conn, _ = self.server.accept()
        except OSError:
            return  # closed before OpenOCD connected
        clock = 0
        with conn:
            while chunk := conn.recv(65536):
                reply = bytearray()
                for c in chunk:
                    if c in b"01234567":
                        pins = c - ord("0")
                        if pins & 4 and not clock:
                            self.rising_edge(pins >> 1 & 1, pins & 1)
                        clock = pins & 4
                    elif c == ord("R"):
                        reply.append(ord("0") + (self.shift & 1))
                    elif c == ord("Q"):
                        return
                conn.sendall(reply)

    def close(self):
        self.server.close()

    def rising_edge(self, tms, tdi):
        if self.state == "capture-ir":
            self.shift, self.length = 1, 4
        elif self.state == "capture-dr":
            self.shift, self.length = {
                IDCODE: (0x4BA00477, 32),
                DPACC: (self.result << 3 | ACK_OK, 35),
                APACC: (self.result << 3 | ACK_OK, 35),
            }.get(self.ir, (0, 1))
        elif self.state in ("shift-ir", "shift-dr"):
            self.shift = self.shift >> 1 | tdi << (self.length - 1)
        self.state = TAP[self.state][tms]
        if self.state == "reset":
            self.ir = IDCODE
        elif self.state == "update-ir":
            self.ir = self.shift
        elif self.state == "update-dr" and self.ir in (DPACC, APACC):
            self.transfer(self.ir == APACC, self.shift)

    def transfer(self, is_ap, scan):
        read, address, value = scan & 1, (scan >> 1 & 3) << 2, scan >> 3
        if read:
            self.result = self.ap_value(address) if is_ap else self.dp_read(address)
        elif is_ap:
            self.ap_write(address, value)
        else:
            self.dp_write(address, value)

    # Debug port.
    def dp_read(self, address):
        if address == 0x4:
            # Power-up acknowledge bits follow the request bits.
            return self.ctrl & 0x50000000 | (self.ctrl & 0x50000000) << 1
        return self.select if address == 0x8 else 0

    def dp_write(self, address, value):
        if address == 0x4:
            self.ctrl = value
        elif address == 0x8:
            self.select = value

    # Access ports.
    def ap_value(self, address):
        ap, register = self.select >> 24, self.select & 0xF0 | address
        if ap == 1:
            return {0x00: self.mdm_status, 0xFC: self.mdm_id}.get(register, 0)
        if ap != 0:
            return 0
        if register == 0x0C:
            value = self.load(self.tar)
            self.advance()
            return value
        if 0x10 <= register <= 0x1C:
            return self.load(self.tar & ~0xF | register & 0xC)
        return {0x00: self.csw, 0x04: self.tar, 0xF8: 0xE00FF003, 0xFC: 0x24770011}.get(
            register, 0
        )

    def ap_write(self, address, value):
        ap, register = self.select >> 24, self.select & 0xF0 | address
        if ap == 1:
            self.mdm_writes.append((register, value))
        elif ap == 0 and register == 0x00:
            # Packed transfers are not supported: that mode reads back as off.
            self.csw = value & ~0x30 if value & 0x30 == 0x20 else value
        elif ap == 0 and register == 0x04:
            self.tar = value
        elif ap == 0 and register == 0x0C:
            self.memory_writes.append(self.tar)
            self.advance()
        elif ap == 0 and 0x10 <= register <= 0x1C:
            self.memory_writes.append(self.tar & ~0xF | register & 0xC)

    def advance(self):
        if self.csw & 0x30 == 0x10:
            self.tar += 1 << (self.csw & 7)

    def load(self, address):
        self.memory_reads.append(address)
        word = address & ~3
        if word + 4 <= len(self.flash):
            value = int.from_bytes(self.flash[word : word + 4], "little")
            if word == 0:
                self.flash_reads_at_0 += 1
                if self.flaky:
                    value ^= self.flash_reads_at_0
            return value
        return self.registers.get(word, 0)

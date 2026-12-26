#!/usr/bin/env python3
"""Analyse a raw Cortex-M image: load base, header fields, and checksum candidates.

Usage: scripts/re/02bd_header.py IMAGE.bin

Prints offsets, counts, and hashes only. It never prints image bytes beyond
single 32-bit words, and it writes nothing. Run it on binaries that stay
outside the repo (for example dumped under /tmp from GCD_FIXTURES_DIR).
"""

import struct
import sys
import zlib

BASE_CANDIDATES = [
    0x00000000,
    0x00020000,
    0x00100000,
    0x08000000,
    0x10000000,
    0x1FFC0000,
    0x20000000,
    0x2001B330 & 0xFFFF0000,
]


def words_le(data, offset, count):
    """Read `count` little-endian u32 words starting at `offset`."""
    end = offset + 4 * count
    return struct.unpack_from("<%dI" % count, data, offset) if end <= len(data) else ()


def vector_table_score(data, base, size):
    """Count vector table entries 1..63 that are Thumb addresses inside the image."""
    entries = words_le(data, 0, 64)
    hits = 0
    for value in entries[1:]:
        if value & 1 and base <= (value & ~1) < base + size:
            hits += 1
    return hits


def literal_pointer_score(data, base, size):
    """Count aligned words that look like Thumb pointers into [base, base+size)."""
    count = len(data) // 4
    values = struct.unpack_from("<%dI" % count, data, 0)
    return sum(1 for v in values if v & 1 and base <= (v & ~1) < base + size)


def ascii_runs(data, start, end, min_len=6):
    """Return (offset, text) for printable ASCII runs in [start, end)."""
    runs = []
    run_start = None
    for i in range(start, min(end, len(data))):
        c = data[i]
        if 0x20 <= c < 0x7F:
            if run_start is None:
                run_start = i
        else:
            if run_start is not None and i - run_start >= min_len:
                runs.append((run_start, data[run_start:i].decode("ascii")))
            run_start = None
    if run_start is not None and min(end, len(data)) - run_start >= min_len:
        runs.append((run_start, data[run_start:min(end, len(data))].decode("ascii")))
    return runs


def find_word(data, start, end, value):
    """Offsets (4-byte aligned) in [start, end) where a u32 equals `value`."""
    hits = []
    for off in range(start, min(end, len(data) - 3), 4):
        if struct.unpack_from("<I", data, off)[0] == value:
            hits.append(off)
    return hits


def crc16_ccitt(data, init=0xFFFF):
    crc = init
    for b in data:
        crc ^= b << 8
        for _ in range(8):
            crc = ((crc << 1) ^ 0x1021) & 0xFFFF if crc & 0x8000 else (crc << 1) & 0xFFFF
    return crc


def fletcher16(data):
    s1 = s2 = 0
    for b in data:
        s1 = (s1 + b) % 255
        s2 = (s2 + s1) % 255
    return (s2 << 8) | s1


def checksum_variants(data):
    """Map of name -> value over the whole image and a few common sub-ranges."""
    out = {}
    ranges = {
        "all": (0, len(data)),
        "minus_last4": (0, len(data) - 4),
        "minus_last8": (0, len(data) - 8),
        "from_0x400": (0x400, len(data)),
        "from_0x400_minus_last4": (0x400, len(data) - 4),
    }
    for label, (lo, hi) in ranges.items():
        chunk = data[lo:hi]
        out["crc32/%s" % label] = zlib.crc32(chunk) & 0xFFFFFFFF
        out["adler32/%s" % label] = zlib.adler32(chunk) & 0xFFFFFFFF
        out["sum32/%s" % label] = sum(chunk) & 0xFFFFFFFF
        out["sum16/%s" % label] = sum(chunk) & 0xFFFF
        out["neg_sum32/%s" % label] = (-sum(chunk)) & 0xFFFFFFFF
        out["crc16_ccitt/%s" % label] = crc16_ccitt(chunk)
        out["fletcher16/%s" % label] = fletcher16(chunk)
    return out


def main(argv):
    if len(argv) != 2:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    with open(argv[1], "rb") as fh:
        data = fh.read()
    size = len(data)
    print("size: %d bytes (0x%x)" % (size, size))

    sp, reset = words_le(data, 0, 2)
    print("word0 (initial SP): 0x%08x" % sp)
    print("word1 (reset vector): 0x%08x  thumb=%d" % (reset, reset & 1))

    print("\nBase scoring (vector entries 1..63 and all aligned pointers):")
    for base in BASE_CANDIDATES:
        print(
            "  base 0x%08x  vector_hits=%2d  pointer_hits=%6d"
            % (base, vector_table_score(data, base, size), literal_pointer_score(data, base, size))
        )

    print("\nVector entries that are Thumb addresses inside base 0 (offset, value):")
    for i, value in enumerate(words_le(data, 0, 64)):
        if value & 1 and (value & ~1) < size:
            print("  [%2d] 0x%08x" % (i, value))

    print("\nASCII runs in first 0x400 bytes:")
    for off, text in ascii_runs(data, 0, 0x400):
        print("  0x%04x  %s" % (off, text))

    print("\nASCII runs in last 0x400 bytes:")
    for off, text in ascii_runs(data, max(0, size - 0x400), size):
        print("  0x%08x  %s" % (off, text))

    print("\nWords equal to size or size-derived in first 0x400 bytes:")
    for label, value in [("size", size), ("size-4", size - 4), ("size-8", size - 8), ("size>>2", size >> 2)]:
        hits = find_word(data, 0, 0x400, value)
        print("  %-8s 0x%08x: %s" % (label, value, ", ".join("0x%03x" % h for h in hits) or "none"))

    print("\nWords equal to size or size-derived in last 0x400 bytes:")
    tail_start = size - 0x400
    for label, value in [("size", size), ("size-4", size - 4), ("size-8", size - 8)]:
        hits = find_word(data, tail_start, size, value)
        print("  %-8s 0x%08x: %s" % (label, value, ", ".join("0x%08x" % h for h in hits) or "none"))

    print("\nChecksum candidates (match against 32-bit words in first 0x400 and last 0x400 bytes):")
    variants = checksum_variants(data)
    header_words = {}
    for off in range(0, 0x400, 4):
        header_words.setdefault(struct.unpack_from("<I", data, off)[0], []).append(off)
    tail_words = {}
    for off in range(size - 0x400, size - 3, 4):
        tail_words.setdefault(struct.unpack_from("<I", data, off)[0], []).append(off)
    any_match = False
    for name, value in sorted(variants.items()):
        where = []
        if value in header_words:
            where += ["head@0x%03x" % o for o in header_words[value]]
        if value in tail_words:
            where += ["tail@0x%08x" % o for o in tail_words[value]]
        if where:
            any_match = True
            print("  MATCH %-28s 0x%08x at %s" % (name, value, ", ".join(where)))
    if not any_match:
        print("  no variant matched a 32-bit word in the header or tail")
    print("\nvariants tested: %d" % len(variants))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

#!/usr/bin/env python3
"""Integrity hunt for region 0x02bd, and a look at the 0x0505 loader (R5).

Usage: python3 -I scripts/re/02bd_integrity.py GCD_FILE

Reads the GCD container directly and writes nothing. It tests:

- SHA and MD5 digests, and CRC variants (CRC-32C, CRC-32/BZIP2, several
  CRC-16 variants), over region 0x02bd and sub-ranges. A result is compared
  with the 32-bit words of the first and last 0x400 bytes, and with the
  descriptor fields. Each match is printed with its offset.
- The GCD type-1 fixers, against a one-byte sum of each range (weak evidence).
- The 0x0505 loader: well-known hash constants in its literal pool and in the
  image, and literal loads whose value is the size of 0x02bd.

Prints offsets, counts and match results only. It never prints image bytes
beyond single 32-bit words. Loop detection is not done: there is no
disassembler here, so the loader part is literal-pool evidence only.
"""

import hashlib
import struct
import sys

MAIN_REGION = 0x02BD
LOADER_REGION = 0x0505
LOADER_BASE = 0x1FFC0000
EDGE = 0x400
FIELD_LIST, FIELD_VALUES, RECTIFIER, END = 0x0006, 0x0007, 0x0001, 0xFFFF
FIELD_END = 0x5003

# Hash and checksum constants that a loader would load to run an algorithm.
CONSTANTS = [
    ("sha1 init h0", 0x67452301),
    ("sha1 init h1", 0xEFCDAB89),
    ("sha1 init h2", 0x98BADCFE),
    ("sha1 init h3", 0x10325476),
    ("sha1 init h4", 0xC3D2E1F0),
    ("sha256 init h0", 0x6A09E667),
    ("sha256 init h1", 0xBB67AE85),
    ("sha256 K[0]", 0x428A2F98),
    ("sha256 K[63]", 0xC67178F2),
    ("md5 T[0]", 0xD76AA478),
    ("crc32 poly (reflected)", 0xEDB88320),
    ("crc32c poly (reflected)", 0x82F63B78),
]


def parse_gcd(data):
    """Return (records, fixers, regions). Regions map block type -> dict."""
    if data[:8] != b"GARMINd\0":
        raise ValueError("not a GCD file")
    pos = 8
    records = []
    while True:
        kind, length = struct.unpack_from("<HH", data, pos)
        pos += 4
        if kind == END and length == 0:
            break
        records.append((kind, data[pos : pos + length]))
        pos += length
    fixers = [payload[0] for kind, payload in records if kind == RECTIFIER and payload]

    regions = {}
    i = 0
    while i < len(records):
        kind, payload = records[i]
        if kind == FIELD_LIST and i + 1 < len(records) and records[i + 1][0] == FIELD_VALUES:
            fids = []
            for j in range(0, len(payload) - 1, 2):
                fid = struct.unpack_from("<H", payload, j)[0]
                if fid == FIELD_END:
                    break
                fids.append(fid)
            fields = decode_values(fids, records[i + 1][1])
            block = fields.get(0x100A)
            j = i + 2
            chunks = []
            while block is not None and j < len(records) and records[j][0] == block:
                chunks.append(records[j][1])
                j += 1
            if block is not None and chunks:
                regions[block] = {"fields": fields, "payload": b"".join(chunks), "chunks": chunks}
            i = max(j, i + 2)
        else:
            i += 1
    return records, fixers, regions


def field_width(fid):
    if fid == 0x4007:
        return 31
    return {0x0000: 1, 0x1000: 2, 0x2000: 4}[fid & 0xF000]


def decode_values(fids, payload):
    fields = {}
    pos = 0
    for fid in fids:
        width = field_width(fid)
        raw = payload[pos : pos + width]
        pos += width
        if width == 31:
            fields[fid] = raw
        else:
            fields[fid] = int.from_bytes(raw, "little")
    return fields


def words_le(data, lo, hi):
    """Map of u32 value -> offsets for aligned words in [lo, hi)."""
    out = {}
    for off in range(lo, min(hi, len(data) - 3), 4):
        out.setdefault(struct.unpack_from("<I", data, off)[0], []).append(off)
    return out


def reflect(value, width):
    return int(format(value, "0%db" % width)[::-1], 2)


def crc(data, width, poly, init, refin, refout, xorout):
    """Generic table-driven CRC. Slow in Python, fine for one pass per variant."""
    mask = (1 << width) - 1
    if refin:
        rpoly = reflect(poly, width)
        table = []
        for i in range(256):
            t = i
            for _ in range(8):
                t = (t >> 1) ^ rpoly if t & 1 else t >> 1
            table.append(t)
        value = reflect(init, width)
        for b in data:
            value = table[(value ^ b) & 0xFF] ^ (value >> 8)
        value &= mask
        if not refout:
            value = reflect(value, width)
    else:
        top = 1 << (width - 1)
        table = []
        for i in range(256):
            t = i << (width - 8)
            for _ in range(8):
                t = ((t << 1) ^ poly) & mask if t & top else (t << 1) & mask
            table.append(t)
        value = init & mask
        shift = width - 8
        for b in data:
            value = ((value << 8) & mask) ^ table[((value >> shift) ^ b) & 0xFF]
        if refout:
            value = reflect(value, width)
    return (value ^ xorout) & mask


# name -> (width, poly, init, refin, refout, xorout)
CRC_VARIANTS = {
    "crc32c": (32, 0x1EDC6F41, 0xFFFFFFFF, True, True, 0xFFFFFFFF),
    "crc32/bzip2": (32, 0x04C11DB7, 0xFFFFFFFF, False, False, 0xFFFFFFFF),
    "crc16/xmodem": (16, 0x1021, 0x0000, False, False, 0x0000),
    "crc16/aug-ccitt": (16, 0x1021, 0x1D0F, False, False, 0x0000),
    "crc16/genibus": (16, 0x1021, 0xFFFF, False, False, 0xFFFF),
    "crc16/kermit": (16, 0x1021, 0x0000, True, True, 0x0000),
    "crc16/x-25": (16, 0x1021, 0xFFFF, True, True, 0xFFFF),
    "crc16/modbus": (16, 0x8005, 0xFFFF, True, True, 0x0000),
    "crc16/arc": (16, 0x8005, 0x0000, True, True, 0x0000),
    "crc16/usb": (16, 0x8005, 0xFFFF, True, True, 0xFFFF),
    "crc16/dnp": (16, 0x3D65, 0x0000, True, True, 0xFFFF),
}

DIGESTS = ["md5", "sha1", "sha224", "sha256", "sha384", "sha512", "sha3_256"]


def ranges_for(n):
    """Labelled (lo, hi) ranges over an image of n bytes."""
    out = [("all", 0, n)]
    for k in (4, 8, 12, 16, 20, 32, 64):
        out.append(("minus%d" % k, 0, n - k))
    for start in (0x100, 0x200, EDGE):
        out.append(("from0x%x" % start, start, n))
        out.append(("from0x%x_minus4" % start, start, n - 4))
    return out


def digest_words(digest):
    """Both byte orders of each 32-bit word of a digest, as u32 values."""
    values = set()
    for i in range(0, len(digest) - 3, 4):
        chunk = digest[i : i + 4]
        values.add(int.from_bytes(chunk, "little"))
        values.add(int.from_bytes(chunk, "big"))
    return values


def report_match(label, value, bits, head, tail, descriptor):
    where = []
    if value in head:
        where += ["head@0x%03x" % o for o in head[value]]
    if value in tail:
        where += ["tail@0x%08x" % o for o in tail[value]]
    notes = [name for name, v in descriptor.items() if v == value]
    if where or notes:
        strength = "strong" if bits >= 32 else "weak (%d-bit, chance hits expected)" % bits
        print("  MATCH %-40s 0x%0*x (%s) at %s%s" % (
            label, bits // 4, value, strength,
            ", ".join(where) or "-",
            "  descriptor: " + ", ".join(notes) if notes else "",
        ))
        return True
    return False


def test_region(image, descriptor, fixers):
    n = len(image)
    head = words_le(image, 0, EDGE)
    tail = words_le(image, n - EDGE, n)
    hits = 0
    print("\nDigests (whole image and sub-ranges, against header and tail words):")
    for label, lo, hi in ranges_for(n):
        chunk = image[lo:hi]
        for name in DIGESTS:
            digest = hashlib.new(name, chunk).digest()
            for w in digest_words(digest):
                if report_match("%s/%s" % (name, label), w, 32, head, tail, descriptor):
                    hits += 1
            if digest in image[:EDGE] or digest in image[n - EDGE :]:
                hits += 1
                print("  MATCH %-40s full digest in header or tail" % ("%s/%s" % (name, label)))
    print("  digest word matches: %d" % hits)

    print("\nCRC variants (table-driven, every range):")
    crc_hits = 0
    for label, lo, hi in ranges_for(n):
        chunk = image[lo:hi]
        for name, params in CRC_VARIANTS.items():
            width = params[0]
            value = crc(chunk, *params)
            if report_match("%s/%s" % (name, label), value, width, head, tail, descriptor):
                crc_hits += 1
    print("  CRC matches: %d" % crc_hits)

    print("\nType-1 fixers (one byte each; weak evidence):")
    ranges = ranges_for(n)
    byte_sums = {label: (0x100 - (sum(image[lo:hi]) & 0xFF)) & 0xFF for label, lo, hi in ranges}
    matched = []
    for index, fixer in enumerate(fixers):
        for label, expect in byte_sums.items():
            if expect == fixer:
                matched.append((index, label))
    for index, label in matched:
        print("  fixer %d equals the one-byte fixer of range %s" % (index, label))
    print("  fixer matches: %d (out of %d fixers x %d ranges = %d chances)" % (
        len(matched), len(fixers), len(ranges), len(fixers) * len(ranges)))
    return hits + crc_hits


def literal_loads(image, base):
    """Thumb literal loads: (site, literal address, value). T1 and T2 forms only."""
    out = []
    off = 0
    n = len(image)
    while off + 2 <= n:
        hw = struct.unpack_from("<H", image, off)[0]
        addr = base + off
        if hw & 0xF800 == 0x4800:
            lit = ((addr + 4) & ~3) + ((hw & 0xFF) << 2)
        elif hw & 0xFF7F == 0xF85F and off + 4 <= n:
            hw2 = struct.unpack_from("<H", image, off + 2)[0]
            imm = hw2 & 0xFFF
            lit = ((addr + 4) & ~3) + (imm if hw & 0x80 else -imm)
            off += 4
            if lit - base >= 0 and lit - base + 4 <= n:
                out.append((addr, lit, struct.unpack_from("<I", image, lit - base)[0]))
            continue
        else:
            off += 2
            continue
        if lit - base >= 0 and lit - base + 4 <= n:
            out.append((addr, lit, struct.unpack_from("<I", image, lit - base)[0]))
        off += 2
    return out


def test_loader(loader, main_size):
    print("\n== Loader (0x%04x, %d bytes at 0x%08x) ==" % (LOADER_REGION, len(loader), LOADER_BASE))
    names = {v: name for name, v in CONSTANTS}
    print("Hash/CRC constants in the loader image (aligned words, both byte orders):")
    found = 0
    for name, value in CONSTANTS:
        for order, raw in (("le", struct.pack("<I", value)), ("be", struct.pack(">I", value))):
            off = 0
            while True:
                off = loader.find(raw, off)
                if off < 0 or off % 4:
                    if off < 0:
                        break
                    off += 1
                    continue
                found += 1
                print("  %-26s %s at 0x%08x" % (name, order, LOADER_BASE + off))
                off += 4
    if not found:
        print("  none")

    sites = literal_loads(loader, LOADER_BASE)
    print("\nLiteral loads: %d resolved (T1 and T2 forms, linear sweep)" % len(sites))
    const_loads = [(s, lit, v) for s, lit, v in sites if v in names]
    print("  loads of a hash/CRC constant: %d" % len(const_loads))
    for site, lit, value in const_loads[:20]:
        print("    0x%08x loads %-24s from literal 0x%08x" % (site, names[value], lit))
    for label, size in (("size", main_size), ("size-4", main_size - 4), ("size-8", main_size - 8)):
        hits = [(s, lit) for s, lit, v in sites if v == size]
        print("  loads of 0x%08x (%s): %d%s" % (
            size, label, len(hits),
            "" if not hits else ", first at 0x%08x" % hits[0][0]))
    print("  Loop detection: not done (no disassembler). This is literal-pool evidence only.")


def main(argv):
    if len(argv) != 2:
        print(__doc__.strip(), file=sys.stderr)
        return 2
    with open(argv[1], "rb") as fh:
        data = fh.read()
    records, fixers, regions = parse_gcd(data)
    print("records: %d, type-1 fixers: %d" % (len(records), len(fixers)))
    if MAIN_REGION not in regions:
        print("no region 0x%04x in this file" % MAIN_REGION, file=sys.stderr)
        return 2
    main_region = regions[MAIN_REGION]
    image = main_region["payload"]
    fields = main_region["fields"]
    print("region 0x%04x: %d bytes in %d records" % (MAIN_REGION, len(image), len(main_region["chunks"])))
    print("descriptor: " + ", ".join("0x%04x=%s" % (k, ("0x%x" % v) if isinstance(v, int) else v.hex())
                                     for k, v in sorted(fields.items()) if isinstance(v, int)))
    descriptor = {"0x%04x" % k: v for k, v in fields.items() if isinstance(v, int)}
    test_region(image, descriptor, fixers)

    if LOADER_REGION in regions:
        test_loader(regions[LOADER_REGION]["payload"], len(image))
    else:
        print("no loader region 0x%04x in this file" % LOADER_REGION)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))

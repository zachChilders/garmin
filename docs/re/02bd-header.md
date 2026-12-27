# RE notes: 0x02bd image, header and load base

Source: region `0x02bd` of `Forerunner245_1370.gcd` (5 079 040 bytes, 0x4d8000).
Dumped with `gcd dump` into a temp directory outside the repo. No image bytes
are committed. Analysis script: `scripts/re/02bd_header.py IMAGE.bin` (prints
offsets, counts and hashes only).

## Result

- **Load base: 0x00003000 (corrected, C1).** String-pointer scoring favours `0x3000` by a wide margin over base 0. Base 0 was wrong. See "Load base" below. UNVERIFIED ON HARDWARE.
- **No header magic, length word or CRC/hash field found.** Neither the first 0x400 bytes nor the last 0x400 bytes contain a printable string, a word equal to the image size (or size-4, size-8), or a word matching any tested checksum.
- The image starts directly with a Cortex-M vector table (the first 0x100 bytes).

## Load base

| Candidate base | Vector entries 1..63 that are Thumb addresses inside the image | Aligned Thumb pointers into the image |
|---|---|---|
| 0x00000000 | **58** | 33 168 |
| 0x00020000 | 0 | 16 503 |
| 0x00100000 | 0 | 9 329 |
| 0x08000000 | 0 | 1 104 |
| 0x10000000 | 0 | 2 432 |
| 0x1ffc0000 | 0 | 10 262 |
| 0x20000000 | 0 | 9 898 |
| 0x20010000 | 0 | 6 713 |

**Correction (C1).** The vector-table test above does not decide the base, and the
base-0 conclusion is wrong. Table words fall inside the image at both base 0 and base
`0x3000`, so the test cannot tell them apart. That is a blind spot in the method, not
evidence for base 0.

Authoritative test: string-pointer scoring, `tools/re` subcommand `base`. For a candidate
base `B`, each printable string at image offset `o` (at least 6 bytes) is a hit when the
word `o + B` appears at an aligned offset in the image. A linker's pointer table produces
these hits.

| Candidate base | String-pointer hits |
|---|---|
| **0x00003000** | **703** |
| 0x00003100 | 56 |
| 0x00002f00 | 50 |
| 0x00003200 | 49 |
| 0x00000000 | 28 |

Winner: `0x3000`, 25 times the score of base 0. The fixture-gated test
`fixture_region_scores_0x3000_above_base_zero` in `tools/re/src/base.rs` asserts this on
the stock file. The operator's count was 582 at base `0x3000` and 28 at base 0; the base-0
figure matches, and the `0x3000` figure differs because the string extraction differs
(this tool uses printable runs of 6 or more bytes, with four lowercase letters in a row,
as in `tools/re strings`). The ranking does not depend on that difference.

Reset vector and the image offset: the reset handler is at image offset `0x1f0` (`CPSID I`,
then `MSR`, `DSB`, `LDR sp` and `BX`), so `0x3000 + 0x1f0 = 0x31f0`, which is the reset
vector `0x31f1` with the Thumb bit cleared. The entry is at physical `0x31f0`.

Image offset `0x400` is physical `0x3400`, which is code. The Kinetis flash configuration
field is not in this image: it sits in a bootloader in the first `0x3000` bytes, which is not
part of the `0x02bd` region. UNVERIFIED ON HARDWARE.

Initial SP is `0x2001b330`, which lies in the `0x2000xxxx` RAM window. This
matches the SP recorded in the plan.

Handlers that repeat across many entries (`0x94ed`, entries 18 to 28 and
others) look like one default-handler stub. This is consistent with the
vector table, but the stub has not been decoded yet.

## Header (first 0x400 bytes)

- No printable ASCII run of 6 or more characters.
- No word equal to the image size `0x004d8000`, `size-4` or `size-8`.
- The vector table fills offsets `0x000` to `0x0fc`. The remaining bytes in
  `0x100` to `0x3ff` are not yet classified.

## Tail (last 0x400 bytes)

- No printable ASCII run of 6 or more characters.
- No word equal to `size`, `size-4` or `size-8`.

## Checksum and hash candidates tested

Each variant was computed over the whole image and over four sub-ranges
(`all`, `minus last 4`, `minus last 8`, `from 0x400`, `from 0x400 minus last 4`).
The result was compared with every 32-bit word in the first and last 0x400
bytes. 35 variants in total:

- CRC-32 (zlib polynomial, `zlib.crc32`)
- Adler-32
- Sum-32 (mod 2^32), sum-16, and the negated sum-32
- CRC-16/CCITT (init `0xffff`, poly `0x1021`, no reflection)
- Fletcher-16

**No match.** The stored checksum, if any, is not in the first or last 0x400
bytes, and none of these functions matches a word there.

## Integrity hunt (R5)

`scripts/re/02bd_integrity.py` tests more digests and checksums. It reads the
GCD container directly, so no image file is written. It was run on the stock
1370 file.

**Verdict: no integrity value found in the searched space.** None of the tests
below matched a word in the first or last 0x400 bytes of region 0x02bd, nor a
descriptor field, nor a GCD type-1 fixer.

What was tested:

- Digests: MD5, SHA-1, SHA-224, SHA-256, SHA-384, SHA-512 and SHA3-256. Each
  word of each digest was compared in both byte orders, and each full digest
  was searched for as bytes. 14 ranges: the whole image, minus 4, 8, 12, 16,
  20, 32 and 64 bytes, and from offsets 0x100, 0x200 and 0x400 (with and
  without the last 4 bytes).
- CRCs: CRC-32C, CRC-32/BZIP2, and 10 CRC-16 variants (XMODEM, AUG-CCITT,
  GENIBUS, KERMIT, X-25, MODBUS, ARC, USB, DNP), each over the same 14 ranges.
  The CRC code matches the published check value for each variant on
  `"123456789"`.
- Type-1 fixers: the five fixers in the GCD, compared with the one-byte sum
  of each range. Zero matches out of 70 chances.
- The test code was checked with a planted SHA-1 word: it reports the match
  at `head@0x010`.

Descriptor fields for 0x02bd (`0x1009=0x0c04`, `0x100d=0x055a`,
`0x1014=0xd2`, `0x1015=0x320`, `0x2015=0x4d8000`) were not matched by any
tested value.

### Loader (0x0505)

- No SHA-1, SHA-256, MD5 or CRC-32/CRC-32C constant appears in the loader
  image, in either byte order at aligned offsets.
- 868 Thumb literal loads resolve (T1 and T2 forms, linear sweep). None loads
  a hash or CRC constant.
- No literal load gives the size of region 0x02bd (`0x004d8000`), nor `size-4`
  or `size-8`. So the loader does not seem to hold a loop bound equal to the
  image size.
- Loop detection was not done. There is no disassembler on this machine, so
  the loader result is literal-pool evidence only. A loop that reads the whole
  image could still exist.

### What this does not rule out

- A signature (for example RSA or ECDSA) over the image. These tests cannot
  find one. Verifying a signature would need a key in the loader or in the
  updater, which this test does not check.
- A checksum with a different polynomial, init or range than those tested.
- A check that uses a constant-free algorithm or runs at boot from code other
  than the loader.
- Hash constants loaded from unaligned addresses. The loader search used
  aligned words only.

## Reproduce

Load base (authoritative, C1):

```sh
GCD_FIXTURES_DIR=<fixtures> cargo run -p fr245-re -- --region 0x02bd --base 0 base
GCD_FIXTURES_DIR=<fixtures> cargo test -p fr245-re fixture_region_scores_0x3000_above_base_zero
```

```sh
python3 -I scripts/re/02bd_integrity.py "$GCD_FIXTURES_DIR/Forerunner245_1370.gcd"
python3 -I scripts/re/02bd_header.py IMAGE.bin    # R2 script, needs a dumped image
```

The integrity script takes about two minutes on the 5 MB image, mostly for the
table-driven CRCs. It prints counts and offsets only.

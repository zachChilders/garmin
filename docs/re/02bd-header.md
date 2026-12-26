# RE notes: 0x02bd image, header and load base

Source: region `0x02bd` of `Forerunner245_1370.gcd` (5 079 040 bytes, 0x4d8000).
Dumped with `gcd dump` into a temp directory outside the repo. No image bytes
are committed. Analysis script: `scripts/re/02bd_header.py IMAGE.bin` (prints
offsets, counts and hashes only).

## Result

- **Load base: 0x00000000.** Confirmed by vector-table evidence. Other candidate bases score zero.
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

The vector table is the strongest evidence. At base 0, 58 of 63 entries
point into the image, and the reset vector (`0x31f1`, Thumb bit set) points
to offset `0x31f0`. The pointer count alone does not decide the base, because
small values are common in any image. Only the vector table is used as the
decision criterion.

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

## Not yet tested

- Other CRC polynomials, reflected CRCs, CRC-32C, CRC-16 variants with other init values, and SHA-256 or SHA-1 digests.
- Checksums stored in the GCD container (type-1 fixers, descriptor fields) that cover the image. These belong to the container, not the image header.
- Ranges other than the five above, such as an interior header at a non-zero offset.
- Loader-side checks. These are in the 0x0505 region, which R1 analyses.

## Reproduce

```sh
gcd dump "$GCD_FIXTURES_DIR/Forerunner245_1370.gcd" /tmp/r2/base
python3 -I scripts/re/02bd_header.py /tmp/r2/base_02bd_d.bin
```

# Differential test: Rust `gcd` against the Python reference

Run with `scripts/diff-python.sh` (local only, not in CI):

```sh
GCD_FIXTURES_DIR=<stock dir> GCD_PARSER=<gcd-parser checkout> scripts/diff-python.sh
```

Each file is dumped with `gcddump.py` and with `gcd dump`, then compiled
with `gcdcompile.py` and `gcd compile`. The checks are:

- **A:** Python compile of the Python recipe equals Rust compile of the same recipe.
- **B:** Rust dump plus Python compile equals Python dump plus Python compile.
- **Stock (1370 only, required):** the Python rebuild equals the stock file.
- **Stock (SensorHub, ANTBLE):** reported, not required. Both start with a `0xff40` record that neither tool reproduces (`grmn/gcd.py:16`), so a mismatch is expected.

Hashes are SHA-256.

| File | Python dump + compile | Rust compile of Python recipe | Rust dump + Python compile | Stock file | Result |
|---|---|---|---|---|---|
| `Forerunner245_1370.gcd` | `8ebefacf…5a366adc` | equal (A) | equal (B) | equal | PASS |
| `Forerunner245_SensorHub_1804.gcd` | `f72b7fc3…dbd73827` | equal (A) | equal (B) | differs (expected) | PASS |
| `Forerunner245_ANTBLE_615.gcd` | `2054e124…0242859` | equal (A) | equal (B) | differs (expected) | PASS |

Full hashes for the 1370 file (equal to stock):
`8ebefacf6bcc00bec0fb271596abfb9618f9a3114d32b3a106fbd27d5a366adc`

Full hashes for the other two files:

- SensorHub, Python rebuild: `f72b7fc318af8b00fdebda1d0ac90d130860618c38b38ef58c8f91e6dbd73827`
- SensorHub, stock: `007b441431c0859b89628624c7ac4d47be0aece233f8b73ae115304da92d1913`
- ANTBLE, Python rebuild: `2054e12417cb6e5713a55695da452b7486dcf56b84fd33596eef9b5f50242859`
- ANTBLE, stock: `8848f6e679ff3913b80f31b63e385d444ca3e83e3dfb54ed3253523dbf417469`

Outcome: all checks pass. The 1370 rebuild is byte-identical to stock.

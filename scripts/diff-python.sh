#!/usr/bin/env bash
# Differential test: Rust `gcd` against the Python reference (grmn) on the
# three FR245 GCD files. Local only, not run in CI.
#
# Needs:
#   GCD_FIXTURES_DIR  directory with the stock .gcd files (never committed)
#   GCD_PARSER        gcd-parser checkout (default: $HOME/src/gcd-parser)
#   GCD_BIN           optional prebuilt gcd binary (default: release build)
#
# Writes only under a temp directory, removed on exit unless KEEP_TMP=1.
# Exit status is non-zero if a step fails, or if the Python and Rust outputs
# differ, or if the 1370 rebuild differs from the stock file. The
# SensorHub and ANTBLE stock files start with a 0xff40 record that neither
# tool reproduces, so their stock comparison is reported, not enforced.
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/.." && pwd)"
REF="${GCD_PARSER:-$HOME/src/gcd-parser}"
FIX="${GCD_FIXTURES_DIR:?set GCD_FIXTURES_DIR to the stock GCD directory}"
FILES=(Forerunner245_1370 Forerunner245_SensorHub_1804 Forerunner245_ANTBLE_615)

GCD="${GCD_BIN:-}"
if [[ -z "$GCD" ]]; then
  cargo build --release -q -p gcd-cli --manifest-path "$ROOT/Cargo.toml"
  GCD="$ROOT/target/release/gcd"
fi
if [[ ! -x "$GCD" ]]; then
  echo "gcd binary not found or not executable: $GCD" >&2
  exit 2
fi

TMP="$(mktemp -d "${TMPDIR:-/tmp}/gcd-diff.XXXXXX")"
cleanup() {
  if [[ "${KEEP_TMP:-0}" != 1 ]]; then
    rm -rf "$TMP"
  fi
}
trap cleanup EXIT

sha() {
  shasum -a 256 "$1" | cut -d' ' -f1
}

# Run one step, keeping its log. On failure, show the log and stop.
step() {
  local log="$1"
  shift
  if ! "$@" >"$log" 2>&1; then
    echo "step failed: $*" >&2
    cat "$log" >&2
    exit 1
  fi
}

overall=0
for f in "${FILES[@]}"; do
  src="$FIX/$f.gcd"
  work="$TMP/$f"
  py_dump="$work/py_dump"
  rs_dump="$work/rs_dump"
  mkdir -p "$py_dump" "$rs_dump"

  if [[ ! -f "$src" ]]; then
    echo "missing stock file: $src" >&2
    exit 2
  fi

  # Python dump, using a relative basename so the recipe's from_file paths
  # stay relative to the dump directory.
  (cd "$py_dump" && step dump-py.log env PYTHONPATH="$REF" python3 "$REF/gcddump.py" "$src" base)
  # Rust dump of the same input into its own directory.
  (cd "$rs_dump" && step dump-rs.log "$GCD" dump "$src" base)

  # Python compile of the Python recipe: the reference output.
  (cd "$py_dump" && step compile-py.log python3 "$REF/gcdcompile.py" base.rcp py.gcd)
  # Rust compile of the same Python recipe.
  (cd "$py_dump" && step compile-rs.log "$GCD" compile base.rcp rs.gcd)
  # Python compile of the Rust recipe.
  (cd "$rs_dump" && step compile-rs-py.log python3 "$REF/gcdcompile.py" base.rcp rs_py.gcd)

  py_sha="$(sha "$py_dump/py.gcd")"
  rs_sha="$(sha "$py_dump/rs.gcd")"
  rs_py_sha="$(sha "$rs_dump/rs_py.gcd")"
  stock_sha="$(sha "$src")"

  # Check A: Python compile == Rust compile, same recipe.
  # Check B: Rust dump + Python compile == Python dump + Python compile.
  a_ok=no; b_ok=no
  [[ "$py_sha" == "$rs_sha" ]] && a_ok=yes
  [[ "$py_sha" == "$rs_py_sha" ]] && b_ok=yes

  stock_note="expected mismatch (0xff40 record, see docs/diff-python.md)"
  stock_ok=no
  if [[ "$py_sha" == "$stock_sha" ]]; then
    stock_ok=yes
    stock_note="equal"
  fi

  result=PASS
  if [[ "$a_ok" != yes || "$b_ok" != yes ]]; then
    result=FAIL
    overall=1
  fi
  if [[ "$f" == Forerunner245_1370 && "$stock_ok" != yes ]]; then
    result=FAIL
    overall=1
    stock_note="NOT equal to stock (required for 1370)"
  fi

  echo "== $f"
  echo "  python dump + python compile  $py_sha"
  echo "  rust compile of python recipe $rs_sha"
  echo "  rust dump + python compile    $rs_py_sha"
  echo "  stock file                    $stock_sha   ($stock_note)"
  echo "  check A (py == rust compile): $a_ok"
  echo "  check B (rust dump path):     $b_ok"
  echo "  result: $result"
done

if [[ "$overall" -eq 0 ]]; then
  echo "ALL CHECKS PASSED"
else
  echo "CHECKS FAILED" >&2
fi
exit "$overall"

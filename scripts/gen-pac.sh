#!/bin/sh
# Regenerates the register API of crates/fr245-pac from svd/fr245-main.svd.
#
# Run by the owner, not by agents. Needs svd2rust (0.37 was the version
# installed when this was written) and form, plus rustfmt. The flags below
# were written from memory and have not been run here: check them against
# `svd2rust --help` and `form --help` on your machine before trusting the output.
#
# The generated sources replace the stub in crates/fr245-pac/src. Commit the
# result. UNVERIFIED ON HARDWARE.
set -eu

root=$(cd "$(dirname "$0")/.." && pwd)
svd="$root/svd/fr245-main.svd"
crate="$root/crates/fr245-pac"
work=$(mktemp -d)

cd "$work"
svd2rust -i "$svd" --target cortex-m
# svd2rust writes lib.rs and, for device linking, possibly build.rs and device.x,
# to the current directory. Copy the link files into the crate before the temp
# directory is removed, or the device link fails.
form -i lib.rs -o "$crate/src/"
for file in build.rs device.x; do
  if [ -f "$file" ]; then
    cp "$file" "$crate/$file"
  fi
done
cd "$crate"
rustfmt --edition 2021 src/lib.rs
rm -rf "$work"
echo "regenerated $crate/src from $svd"
echo "next: cargo build -p fr245-pac --target thumbv7em-none-eabihf"

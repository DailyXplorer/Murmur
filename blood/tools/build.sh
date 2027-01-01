#!/bin/sh
# Builds every program `compare.ts` and `bench.ts` take into the folder given:
#
#   rust-before        the app's code before this work, as the app builds it
#   rust               the app's code now
#   blood              the port
#   blood-system-math  the port with the system's log10, pow and tanh
#
# and, unless `quick` is given, what tells the languages from their settings:
#
#   rust-v3            with the CPU features Blood uses by default
#   rust-v3-mimalloc   and with a fast allocator, as Blood brings its own
#   blood-generic      the port for any 64-bit processor, as Rust by default
#   rust-before-allocs, rust-allocs   counting allocations
#
#   sh build.sh <folder> [quick]
set -eu

# The last commit of `main` before the app's code took what the port taught.
before=30227ed80f791dd51af6709333c659c2b2bd50ab

root=$(cd "$(dirname "$0")/.." && pwd)
mkdir -p "$1"
out=$(cd "$1" && pwd)

rust() {
	name=$1
	oracle=$2
	flags=$3
	shift 3
	(cd "$oracle" && RUSTFLAGS="$flags" CARGO_TARGET_DIR="$out/target/$name" cargo build --release --locked "$@")
	cp "$out/target/$name/release/murmur-oracle" "$out/$name"
}

port() {
	(cd "$3" && BLOOD_CPU="$2" blood build driver/main.blood --release --opt 3 --lto thin -o "$out/$1")
}

rm -rf "$out/before" "$out/system-math"
mkdir -p "$out/before/blood"
# With the toolchain the repository pins: another one is another speed, and
# another Unicode.
git -C "$root/.." archive "$before" rust-toolchain.toml src-tauri/src | tar -x -C "$out/before"
cp -R "$root/oracle" "$out/before/blood/oracle"

rust rust-before "$out/before/blood/oracle" ""
rust rust "$root/oracle" ""
port blood x86-64-v3 "$root"
bun "$root/tools/system-math.ts" "$out/system-math"
port blood-system-math x86-64-v3 "$out/system-math"
[ "${2:-}" = quick ] && exit
rust rust-v3 "$root/oracle" "-C target-cpu=x86-64-v3"
rust rust-v3-mimalloc "$root/oracle" "-C target-cpu=x86-64-v3" --features mimalloc
rust rust-before-allocs "$out/before/blood/oracle" "" --features count-allocs
rust rust-allocs "$root/oracle" "" --features count-allocs
port blood-generic generic "$root"

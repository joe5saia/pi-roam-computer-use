#!/bin/sh
# Builds the Linux driver on x86-64 Linux with Rust, a C++ compiler and nasm: driver-linux/bin/computer-use-driver-linux,
# and its SHA-256 beside it.
#
#   scripts/build-driver-linux.sh
set -eu
cd "$(dirname "$0")/../driver-linux"
# The video encoder builds without it too, but takes three times as long for each picture then.
command -v nasm >/dev/null || { echo "nasm is missing: install it first" >&2; exit 1; }
target=x86_64-unknown-linux-gnu
name=computer-use-driver-linux
# No folder of who built it in the file.
RUSTFLAGS="--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=cargo --remap-path-prefix=$(cd .. && pwd)=." \
	cargo build --release --locked --target "$target"
mkdir -p bin
cp "target/$target/release/computer-use" "bin/.$name"
mv -f "bin/.$name" "bin/$name"
(cd bin && sha256sum "$name" | tee "$name.sha256")

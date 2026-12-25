#!/bin/sh
# Builds AtomForge from https://github.com/albert-hzbn/AtomForge for its extension, and puts it into a folder.
# It draws off-screen there, because extensions/atomforge-app/eframe takes the place of the library with its window.
# What was built once is used again. This needs Python, and on Linux the package libsymspg-dev.
# Usage: tools/extensions/atomforge.sh FOLDER
set -eu
revision=3bf62cb71801b3b6e2fb29e919935cfe7852d3c9
from=https://github.com/albert-hzbn/AtomForge/archive/$revision.tar.gz

to=$1
root=$(cd "$(dirname "$0")/../.." && pwd)
own=$root/extensions/atomforge-app
cache=$root/target/atomforge
source=$cache/AtomForge-$revision
patch=$own/atomforge.patch

mkdir -p "$cache"
if ! cmp -s "$patch" "$source/applied.patch"; then
	echo "Getting $from" >&2
	rm -rf "$source"
	curl --fail --location --silent --show-error --output "$cache/source.tar.gz" "$from"
	tar -xzf "$cache/source.tar.gz" -C "$cache"
	rm "$cache/source.tar.gz"
	patch --quiet --strip 1 --directory "$source" <"$patch"
	printf '\n[patch.crates-io]\neframe = { path = "%s" }\n' "$own/eframe" >>"$source/rust/Cargo.toml"
	cp "$patch" "$source/applied.patch"
fi
# The build of the editor may have its own folder, and its own flags.
unset CARGO_TARGET_DIR RUSTFLAGS
(cd "$source/rust" && cargo build --release -p af-app -p af-ffi-science -p af-ffi-electronic)
python3 "$source/rust/tools/package.py" --no-build --out "$cache/package" >/dev/null
mkdir -p "$to"
rm -rf "$to/atomforge"
cp -r "$cache/package/AtomForge" "$to/atomforge"
cp "$source/LICENSE.txt" "$to/atomforge/"
cp "$source/rust/crates/af-app/res/LICENSE-Codicons.txt" "$to/atomforge/"
cp "$source/rust/crates/af-spglib/vendor/COPYING" "$to/atomforge/LICENSE-spglib.txt"

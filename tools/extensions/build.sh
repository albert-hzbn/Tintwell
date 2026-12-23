#!/bin/sh
# Builds the extensions that come with the editor and puts them beside its program, where it finds them.
# Usage: tools/extensions/build.sh [PROFILE], where the profile is dev, release (the default) or dist.
set -eu
cd "$(dirname "$0")/../.."
profile=${1:-release}
folder=$profile
[ "$profile" = dev ] && folder=debug
target=${CARGO_TARGET_DIR:-target}/$folder

for source in extensions/*/; do
	id=$(basename "$source")
	cargo build --profile "$profile" -p "$id"
	to=$target/extensions/$id
	rm -rf "$to"
	mkdir -p "$to"
	cp "$source/extension.json" "$to/"
	for name in "$id" "$id.exe"; do
		[ -f "$target/$name" ] && cp "$target/$name" "$to/"
	done
	[ -f "$source/LICENSES.md" ] && cp "$source/LICENSES.md" "$to/"
	echo "$to"
done

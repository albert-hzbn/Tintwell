#!/bin/sh
# Builds the editor and the extensions that come with it, and puts them beside its program, where it finds
# them. Both, because a new extension may need a new editor.
# Usage: tools/extensions/build.sh [PROFILE], where the profile is dev, release (the default) or dist.
set -eu
cd "$(dirname "$0")/../.."
profile=${1:-release}
folder=$profile
[ "$profile" = dev ] && folder=debug
target=${CARGO_TARGET_DIR:-target}/$folder

# All in one go: they are built side by side, and libraries that they share only once, as each package alone
# asks for other features of them.
set -- -p app
for source in extensions/*/; do
	set -- "$@" -p "$(basename "$source")"
done
cargo build --profile "$profile" "$@" --bins
for source in extensions/*/; do
	id=$(basename "$source")
	to=$target/extensions/$id
	rm -rf "$to"
	mkdir -p "$to"
	cp "$source/extension.json" "$to/"
	for name in "$id" "$id.exe"; do
		[ -f "$target/$name" ] && cp "$target/$name" "$to/"
	done
	[ -f "$source/LICENSES.md" ] && cp "$source/LICENSES.md" "$to/"
	# The editor works without it, so a system where AtomForge cannot be built only lacks this one.
	if [ "$id" = atomforge-app ] && ! tools/extensions/atomforge.sh "$to"; then
		echo "AtomForge could not be built, so its extension will only say so." >&2
	fi
	echo "$to"
done

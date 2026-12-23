#!/bin/sh
# Fetches VS Code's source at the pinned commit, for its color themes. Building the editor does not need it.
set -eu
cd "$(dirname "$0")"
commit=$(cat VSCODE_COMMIT)
source=../../vendor/vscode

if [ ! -d "$source/.git" ]; then
	git init -q "$source"
	git -C "$source" remote add origin https://github.com/microsoft/vscode
	git -C "$source" config remote.origin.promisor true
	git -C "$source" config remote.origin.partialclonefilter blob:none
fi
if [ "$(git -C "$source" rev-parse -q --verify HEAD || true)" != "$commit" ]; then
	git -C "$source" fetch -q --depth 1 --filter=blob:none origin "$commit"
	# The generator reads single files from the commit, so nothing is checked out.
	git -C "$source" update-ref --no-deref HEAD "$commit"
fi

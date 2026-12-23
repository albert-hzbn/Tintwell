#!/bin/sh
# Fetches VS Code's source at the pinned commit and builds the extension host from it.
set -eu
cd "$(dirname "$0")"
commit=$(cat VSCODE_COMMIT)
source=../../vendor/vscode

if [ ! -d "$source/.git" ]; then
	git init -q "$source"
	git -C "$source" remote add origin https://github.com/microsoft/vscode
	git -C "$source" config remote.origin.promisor true
	git -C "$source" config remote.origin.partialclonefilter blob:none
	git -C "$source" sparse-checkout set src extensions/json-language-features
fi
if [ "$(git -C "$source" rev-parse -q --verify HEAD || true)" != "$commit" ]; then
	git -C "$source" fetch -q --depth 1 --filter=blob:none origin "$commit"
	git -C "$source" checkout -q --detach "$commit"
fi
# Install scripts are not needed, and skipping them avoids running third-party code.
npm ci --ignore-scripts --no-audit --no-fund
npm run -s build

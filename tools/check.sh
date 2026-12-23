#!/usr/bin/env bash
# All checks that a change has to pass, which are those of the CI. Test programs run side by side.
# Usage: tools/check.sh [PACKAGE...]    without a package, all of them
#        tools/check.sh --quick         only format, lints and structure
# What a failing test printed is shown, and stays in target/check/.
set -uo pipefail
cd "$(dirname "$0")/.."
say() { printf '\n== %s\n' "$*"; }

say format
cargo fmt --all --check >/dev/null || { echo "Run cargo fmt."; exit 1; }
say lints
cargo clippy --quiet --workspace --all-targets -- -D warnings || exit 1
if [ "${1:-}" = --quick ]; then
	exec cargo test --quiet -p testing --test structure
fi

say tests
packages=(--workspace)
if [ $# -gt 0 ]; then
	packages=()
	for name in "$@"; do packages+=(-p "$name"); done
fi
export LOGS=$PWD/target/check
mkdir -p "$LOGS"
rm -f "$LOGS"/*.log
cargo test "${packages[@]}" --no-run --message-format=json 2>"$LOGS/build.log" >"$LOGS/build.json" ||
	{ cargo test "${packages[@]}" --no-run; exit 1; }

# A test program expects to run in the folder of its package.
programs() {
	sed -nE '/"overflow_checks":[a-z]+,"test":true\}/s/.*"manifest_path":"([^"]*)\/Cargo.toml".*"executable":"([^"]+)".*/\1 \2/p' \
		"$LOGS/build.json"
}
run() {
	# Two programs may have the same name, so the log keeps the number that Cargo adds.
	log=$LOGS/$(basename "$1")-$(basename "$2").log
	name=$(basename "${log%-*}")
	cd "$1" || exit 1
	if "$2" --test-threads=3 >"$log" 2>&1; then
		echo "$name: $(grep -aoE '[0-9]+ passed.*' "$log")"
	else
		cat "$log"
		echo "FAILED: $name"
		exit 1
	fi
}
export -f run
[ -n "$(programs)" ] || { echo "No tests were found."; exit 1; }
programs | xargs -P 4 -L 1 bash -c 'run "$0" "$1"' && say "all good"

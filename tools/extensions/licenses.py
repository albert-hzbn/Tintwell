#!/usr/bin/env python3
"""Writes extensions/ID/LICENSES.md: the licenses of the libraries that the program of an extension contains.
Usage: tools/extensions/licenses.py ID, after its dependencies have changed. Look at what it prints.
For an extension that brings another program: tools/extensions/licenses.py ID FOLDER PACKAGE, with its Rust workspace."""
import glob
import os
import re
import subprocess
import sys

HEAD = """# Licenses of what is inside this extension

The program contains these libraries. Where a choice includes Apache-2.0, that is the one used
(<https://www.apache.org/licenses/LICENSE-2.0>). The texts of the others follow.
"""
SYSTEMS = ["x86_64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-pc-windows-msvc"]
NAMES = re.compile(r"(LICEN[SC]E|COPYING|UNLICENSE|PATENTS|NOTICE|OFL|UFL)", re.I)

name = sys.argv[1]
root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "../..")
packages = {}
trees = [(root, name)] + ([(sys.argv[2], sys.argv[3])] if len(sys.argv) > 3 else [])
for system, (folder, program) in [(system, tree) for system in SYSTEMS for tree in trees]:
    command = ["cargo", "tree", "-p", program, "-e", "normal", "--target", system, "--prefix", "none", "-f", "{p}|{l}"]
    tree = subprocess.run(command, cwd=folder, capture_output=True, text=True, check=True).stdout
    for line in tree.splitlines():
        package, license = line.replace(" (*)", "").split("|")
        words = package.split()
        # Not those of this project, and none that only run while building.
        if "(/" in package or "(proc-macro)" in package or len(words) < 2:
            continue
        packages[words[0], words[1][1:]] = license

cargo = os.environ.get("CARGO_HOME", os.path.expanduser("~/.cargo"))
text = HEAD + "\n" + "".join(f"- {n} {v}: {l}\n" for (n, v), l in sorted(packages.items()))
for (package, version), license in sorted(packages.items()):
    title = f"\n## {package} {version}\n\n"
    if "Apache-2.0" in license and " AND " not in license:
        continue
    if "MPL-2.0" in license:
        text += title + "Mozilla Public License 2.0: <https://www.mozilla.org/MPL/2.0/>. "
        text += f"Its source: <https://crates.io/crates/{package}/{version}>.\n"
        continue
    files = sorted(glob.glob(f"{cargo}/registry/src/*/{package}-{version}/*"))
    files += sorted(glob.glob(f"{cargo}/registry/src/*/{package}-{version}/fonts/*.txt"))
    files = [f for f in files if NAMES.match(os.path.basename(f)) and os.path.isfile(f)]
    if not files:
        print(f"{package} {version} ({license}) comes without the text of its license", file=sys.stderr)
        text += title + f"The package names the license {license} but has no text of it: "
        text += f"<https://crates.io/crates/{package}/{version}>.\n"
    for file in files:
        with open(file, errors="replace") as content:
            text += title + f"```text\n{content.read().strip()}\n```\n"

path = os.path.join(root, "extensions", name, "LICENSES.md")
with open(path, "w") as file:
    file.write(text)
print(os.path.normpath(path))

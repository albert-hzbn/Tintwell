#!/bin/sh
# Adds Tintwell with its icon to the desktop's list of programs, for this user only.
# Usage: tools/linux/install.sh [PROFILE], after tools/extensions/build.sh with the same profile.
set -eu
cd "$(dirname "$0")/../.."
program=$(pwd)/target/${1:-release}/tintwell
[ -x "$program" ] || { echo "$program is not there. Build it first." >&2; exit 1; }
data=${XDG_DATA_HOME:-$HOME/.local/share}
mkdir -p "$data/applications" "$data/icons/hicolor/scalable/apps"
cp crates/app/icons/tintwell.svg "$data/icons/hicolor/scalable/apps/"
# The name of this file is the window's id, by which desktops find the icon.
cat > "$data/applications/tintwell.desktop" <<END
[Desktop Entry]
Type=Application
Name=Tintwell
GenericName=Text Editor
Comment=Edit texts and code
Exec="$program" %f
Icon=tintwell
Terminal=false
Categories=Utility;TextEditor;
MimeType=text/plain;inode/directory;
StartupWMClass=tintwell
END
echo "$data/applications/tintwell.desktop"

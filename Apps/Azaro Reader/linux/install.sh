#!/bin/sh
# Installs Azaro Reader for the current user: the binary, its icons and the app menu entry.
# Usage: ./install.sh [path to the azaro-reader binary], default is the cargo release build.
set -e
here=$(cd "$(dirname "$0")" && pwd)
bin=${1:-${CARGO_TARGET_DIR:-$here/../target}/release/azaro-reader}
mkdir -p ~/.local/bin ~/.local/share/applications ~/.local/share/icons
install -m 755 "$bin" ~/.local/bin/azaro-reader
cp -r "$here/../../../brand/logo/apps/pdf/hicolor" ~/.local/share/icons/
install -m 644 "$here/azaro-reader.desktop" ~/.local/share/applications/
update-desktop-database ~/.local/share/applications 2>/dev/null || true
gtk-update-icon-cache -q ~/.local/share/icons/hicolor 2>/dev/null || true
echo "Azaro Reader installed: run azaro-reader or find it in the app menu"

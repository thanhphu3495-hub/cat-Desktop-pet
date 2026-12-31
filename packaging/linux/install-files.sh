#!/bin/bash
# Lay out the built app under a package root. Used by both the .deb build and the PKGBUILD.
#   install-files.sh <repo-root> <target-release-dir> <package-root>
set -euo pipefail
repo=$1 bin=$2 root=$3
here="$repo/packaging/linux"
install -Dm755 "$bin/CatCursorPet"        "$root/usr/bin/CatCursorPet"
install -Dm755 "$bin/CatCursorPetOverlay" "$root/usr/bin/CatCursorPetOverlay"
install -Dm644 "$here/cat-cursor-pet.desktop" "$root/usr/share/applications/cat-cursor-pet.desktop"
install -Dm644 "$repo/electron/cat-icon-black.png" "$root/usr/share/icons/hicolor/64x64/apps/cat-cursor-pet.png"
install -Dm644 "$here/70-cat-cursor-pet-mouse.rules" "$root/usr/lib/udev/rules.d/70-cat-cursor-pet-mouse.rules"
install -Dm644 "$repo/LICENSE" "$root/usr/share/licenses/cat-cursor-pet/LICENSE"

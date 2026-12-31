#!/bin/bash
# Build the Ubuntu 24.04 .deb. Run on Ubuntu 24.04 with sudo (the GitHub runner does).
# Ubuntu 24.04 ships no gtk4-layer-shell, so this builds it and ships a private copy in
# /usr/lib/cat-cursor-pet; the overlay finds it through its rpath.
set -euo pipefail
repo=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:-$repo/dist}
LS_VERSION=1.3.0
PRIV=/usr/lib/cat-cursor-pet

sudo apt-get update -qq
sudo apt-get install -y --no-install-recommends \
  build-essential pkg-config meson ninja-build git curl dpkg-dev \
  libwebkit2gtk-4.1-dev libgtk-3-dev libgtk-layer-shell-dev libwebkitgtk-6.0-dev libgtk-4-dev \
  libayatana-appindicator3-dev libx11-dev libwayland-dev wayland-protocols

work=$(mktemp -d)
git clone --depth 1 --branch "v$LS_VERSION" https://github.com/wmww/gtk4-layer-shell.git "$work/ls"
meson setup "$work/ls/build" "$work/ls" --prefix=/usr --libdir="${PRIV#/usr/}" --buildtype=release \
  -Dexamples=false -Ddocs=false -Dtests=false -Dsmoke-tests=false -Dintrospection=false -Dvapi=false
ninja -C "$work/ls/build"
root="$work/root"
DESTDIR="$root" meson install -C "$work/ls/build" # packaged copy (before the root install, which leaves root-owned logs)
sudo meson install -C "$work/ls/build"           # build-time copy for pkg-config
rm -rf "$root/usr/include" "$root$PRIV/pkgconfig"

export PKG_CONFIG_PATH="$PRIV/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export RUSTFLAGS="-C link-arg=-Wl,-rpath,$PRIV"
(cd "$repo/rust" && cargo build --release --locked)
"$repo/packaging/linux/install-files.sh" "$repo" "$repo/rust/target/release" "$root"

version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$repo/rust/Cargo.toml" | head -1)
mkdir -p "$root/DEBIAN" "$work/debian"
echo "Source: cat-cursor-pet" > "$work/debian/control"
deps=$(cd "$work" && dpkg-shlibdeps -O -l"$root$PRIV" -e"$root/usr/bin/CatCursorPet" -e"$root/usr/bin/CatCursorPetOverlay" 2>/dev/null \
       | sed -n 's/^shlibs:Depends=//p')
cat > "$root/DEBIAN/control" <<CTRL
Package: cat-cursor-pet
Version: $version
Architecture: amd64
Maintainer: Cat Cursor Pet Linux port <noreply@github.com>
Depends: $deps, pulseaudio-utils
Recommends: gstreamer1.0-plugins-good
Section: games
Priority: optional
Homepage: https://github.com/GOG1071/cat-Desktop-pet
Description: Desktop cat that follows your cursor and plays with yarn
 A 3D cat that lives on your desktop: it follows the cursor, roams, naps and
 chases yarn balls. Works on Wayland (cursor following on Hyprland) and X11.
CTRL
cat > "$root/DEBIAN/postinst" <<'POST'
#!/bin/sh
set -e
if [ "$1" = configure ]; then
  udevadm control --reload 2>/dev/null || true
  udevadm trigger --subsystem-match=input --action=change 2>/dev/null || true
fi
POST
chmod 755 "$root/DEBIAN/postinst"
mkdir -p "$out"
dpkg-deb --root-owner-group --build "$root" "$out/cat-cursor-pet_${version}_amd64.deb"
echo "built $out/cat-cursor-pet_${version}_amd64.deb"

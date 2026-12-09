#!/usr/bin/env bash
#
# Package an already-built release binary as a Debian package.
#
# usage: packaging/linux/build-deb.sh <version> <binary> <output-dir>
#
# <version> is the release version without the leading "v" (e.g. 0.1.1).
set -euo pipefail

VERSION="${1:?usage: build-deb.sh <version> <binary> <output-dir>}"
BINARY="${2:?usage: build-deb.sh <version> <binary> <output-dir>}"
OUTPUT="${3:?usage: build-deb.sh <version> <binary> <output-dir>}"

ARCH="amd64"
HERE="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"

if [ ! -f "$BINARY" ]; then
  echo "binary not found: $BINARY" >&2
  exit 1
fi

STAGE="$(mktemp -d)"
trap 'rm -rf "$STAGE"' EXIT

PKG="$STAGE/scribble-studio_${VERSION}_${ARCH}"

install -Dm755 "$BINARY" "$PKG/usr/bin/scribble-studio"
install -Dm644 "$HERE/scribble-studio.desktop" "$PKG/usr/share/applications/scribble-studio.desktop"
install -Dm644 "$HERE/scribble-studio.service" "$PKG/usr/lib/systemd/user/scribble-studio.service"
install -Dm644 "$HERE/README.md" "$PKG/usr/share/doc/scribble-studio/README.md"

mkdir -p "$PKG/DEBIAN"
sed "s/@VERSION@/${VERSION}/" "$HERE/control.in" > "$PKG/DEBIAN/control"
chmod 644 "$PKG/DEBIAN/control"

mkdir -p "$OUTPUT"
dpkg-deb --build --root-owner-group "$PKG" "$OUTPUT/scribble-studio_${VERSION}_${ARCH}.deb"

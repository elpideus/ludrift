#!/usr/bin/env bash
# Makes the release package from a release build: dist/ludrift-<version>-<platform>.tar.gz, one
# folder with the programs, the menu entry, the icons and install.sh.
#
#   cargo build --release --workspace
#   scripts/package.sh [TARGET_DIR]       default: target/release
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
built=${1:-$root/target/release}
version=$(sed -n 's/^version = "\(.*\)"/\1/p' "$root/Cargo.toml" | head -1)
platform="linux-$(uname -m)"
name="ludrift-$version"
dist="$root/dist"
pkg="$dist/$name"

programs=(ludrift-gui ludrift ludrift-run ludrift-signin ludrift-steam-bridge)
for p in "${programs[@]}"; do
    [[ -x "$built/$p" ]] || { echo "$built/$p is missing: cargo build --release --workspace" >&2; exit 1; }
done

rm -rf "$pkg"
mkdir -p "$pkg/bin" "$pkg/share/applications" "$pkg/share/icons"
for p in "${programs[@]}"; do install -m755 "$built/$p" "$pkg/bin/$p"; done
install -m644 "$root/packaging/linux/ludrift.desktop" "$pkg/share/applications/ludrift.desktop"
cp -r "$root/branding/kit/icons/hicolor" "$pkg/share/icons/hicolor"
install -m755 "$root/packaging/linux/install.sh" "$pkg/install.sh"
install -m644 "$root/LICENSE" "$root/README.md" "$root/CHANGELOG.md" "$pkg/"
echo "$version" >"$pkg/VERSION"

# the programs must say this version
said=$("$pkg/bin/ludrift" --version)
[[ "$said" == "ludrift $version" ]] || { echo "bin/ludrift says \"$said\", not $version" >&2; exit 1; }

tar -C "$dist" --owner=0 --group=0 --numeric-owner -czf "$dist/$name-$platform.tar.gz" "$name"
rm -rf "$pkg"
echo "$dist/$name-$platform.tar.gz"

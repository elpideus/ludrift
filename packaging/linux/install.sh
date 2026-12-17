#!/usr/bin/env bash
# Installs this Ludrift for you alone, no root needed:
#   ~/.local/share/ludrift/app      its programs (each version beside the others; `current` starts)
#   ~/.local/bin/ludrift            the terminal command
#   the application menu            Ludrift, with its icons
# Ludrift then updates itself (Settings → About → Updates says how).
#
#   ./install.sh            installs this version (or goes back to it)
#   ./install.sh --remove   takes the programs out again; your library, settings and games stay
set -euo pipefail

here=$(cd "$(dirname "$0")" && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
app=${LUDRIFT_DATA_DIR:-$data/ludrift}/app
bin=$HOME/.local/bin
icons=$data/icons/hicolor
entry=$data/applications/ludrift.desktop

refresh() {
    command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$icons" 2>/dev/null || true
    command -v update-desktop-database >/dev/null && update-desktop-database -q "$data/applications" 2>/dev/null || true
}

icon_files() {
    (cd "$here/share/icons/hicolor" && find . -type f)
}

if [[ "${1:-}" == "--remove" ]]; then
    if [[ -L "$bin/ludrift" && "$(readlink "$bin/ludrift")" == "$app/"* ]]; then
        rm -f "$bin/ludrift"
    fi
    rm -f "$entry"
    while read -r f; do rm -f "$icons/$f"; done < <(icon_files)
    rm -rf "$app"
    refresh
    echo "Ludrift's programs are removed. Your library, settings and games are where they were."
    exit 0
fi
[[ $# -eq 0 ]] || { echo "usage: ./install.sh [--remove]" >&2; exit 2; }

version=$(cat "$here/VERSION")
[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+ ]] || { echo "This folder isn't a Ludrift package (VERSION: $version)." >&2; exit 1; }
"$here/bin/ludrift" --version >/dev/null || { echo "Ludrift $version doesn't start on this system." >&2; exit 1; }

# the programs: this version beside the others, then `current` turned to it in one step
dest=$app/versions/$version
mkdir -p "$app/versions"
if [[ "$(cd "$here" && pwd -P)" != "$(cd "$dest" 2>/dev/null && pwd -P)" ]]; then
    rm -rf "$dest.part"
    cp -a "$here" "$dest.part"
    rm -rf "$dest"
    mv "$dest.part" "$dest"
fi
ln -sfn "versions/$version" "$app/.current.new"
mv -T "$app/.current.new" "$app/current"

# the terminal command
mkdir -p "$bin"
ln -sfn "$app/current/bin/ludrift" "$bin/ludrift"

# the application menu
while read -r f; do install -Dm644 "$here/share/icons/hicolor/$f" "$icons/$f"; done < <(icon_files)
mkdir -p "$(dirname "$entry")"
sed "s|^Exec=.*|Exec=\"$app/current/bin/ludrift-gui\" %u|" "$here/share/applications/ludrift.desktop" >"$entry"
refresh

echo "Ludrift $version is installed. Start it from the application menu, or with: ludrift"
case ":$PATH:" in
*":$bin:"*) ;;
*) echo "($bin isn't in your PATH: add it to start Ludrift from a terminal.)" ;;
esac

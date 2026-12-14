#!/usr/bin/env bash
# Puts Ludrift in your application menu: its icons (from branding/kit) and a desktop entry that
# starts the given ludrift-gui. Only touches your own folders (~/.local/share), no root needed.
#
#   scripts/install-desktop.sh [PATH to ludrift-gui]      default: target/release, else target/debug
#   scripts/install-desktop.sh --remove                   takes it out again
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
data=${XDG_DATA_HOME:-$HOME/.local/share}
icons="$data/icons/hicolor"
entry="$data/applications/ludrift.desktop"
sizes=(16 22 24 32 48 64 128 256 512)

refresh() {
    command -v gtk-update-icon-cache >/dev/null && gtk-update-icon-cache -q -t "$icons" 2>/dev/null || true
    command -v update-desktop-database >/dev/null && update-desktop-database -q "$data/applications" 2>/dev/null || true
}

if [[ "${1:-}" == "--remove" ]]; then
    rm -f "$entry" "$icons/scalable/apps/ludrift.svg" "$icons/symbolic/apps/ludrift-symbolic.svg"
    for s in "${sizes[@]}"; do rm -f "$icons/${s}x${s}/apps/ludrift.png"; done
    refresh
    echo "Removed."
    exit 0
fi

gui=${1:-}
if [[ -z "$gui" ]]; then
    for c in "$root/target/release/ludrift-gui" "$root/target/debug/ludrift-gui"; do
        [[ -x "$c" ]] && gui=$c && break
    done
fi
[[ -x "${gui:-}" ]] || { echo "No ludrift-gui found. Build it: cargo build --release --workspace" >&2; exit 1; }
gui=$(realpath "$gui")

kit="$root/branding/kit/icons/hicolor"
for s in "${sizes[@]}"; do
    install -Dm644 "$kit/${s}x${s}/apps/ludrift.png" "$icons/${s}x${s}/apps/ludrift.png"
done
install -Dm644 "$kit/scalable/apps/ludrift.svg" "$icons/scalable/apps/ludrift.svg"
install -Dm644 "$kit/symbolic/apps/ludrift-symbolic.svg" "$icons/symbolic/apps/ludrift-symbolic.svg"
mkdir -p "$(dirname "$entry")"
sed "s|^Exec=.*|Exec=\"$gui\" %u|" "$root/packaging/linux/ludrift.desktop" >"$entry"
refresh
echo "Installed: $entry (starts $gui)"

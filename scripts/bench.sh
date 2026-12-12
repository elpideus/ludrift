#!/usr/bin/env bash
# Ludrift's compositor check: starts the window in a private, invisible KDE session (KWin in
# virtual mode) and checks that a "Ludrift" window really opens under a real Wayland compositor.
# Nothing appears on the real screen and the real session's services are left alone, so it's safe
# to run while someone uses the PC. Exit code 0: the window opened.
#
#   scripts/bench.sh [-- ARGS for ludrift-gui]
#
# Environment:
#   BENCH_WAIT   seconds to wait for the window (default 4)
#   GUI          the program to run (default target/debug/ludrift-gui)
#   BENCH_ENV    extra VAR=value words for the program
#   BENCH_THEN   a shell command to run while the window is open, in the bench's session (so
#                `ludrift` reaches the window's socket); its output is printed at the end
#
# For pictures of the window use the headless renderer instead (no compositor at all):
#   cargo run -p ludrift-app --example shot -- out.png [page] [panel]
# (KWin's own screenshots of a virtual session come out black on this NVIDIA system.)
#
# Why it's built this way (CachyOS notes, 01-KDE-Ricing.md issue 157): the bench gets its own
# XDG_RUNTIME_DIR *before* its D-Bus starts, and that bus can't start (activate) any service.
# Otherwise it starts a second document portal, which unmounts /run/user/1000/doc and breaks
# Flatpak apps. The check at the end makes sure that didn't happen.
set -euo pipefail

if [[ "${1:-}" == "--inner" ]]; then
    shift
    QT_FORCE_STDERR_LOGGING=1 QT_LOGGING_RULES="kwin_scripting.debug=true;js.debug=true" \
        kwin_wayland --virtual --width 1600 --height 1000 --socket ludrift-bench \
        --no-lockscreen --no-global-shortcuts --no-kactivities >"$BENCH/kwin.log" 2>&1 &
    kwin=$!
    for _ in $(seq 100); do
        [[ -S "$XDG_RUNTIME_DIR/ludrift-bench" ]] && break
        sleep 0.1
    done
    export WAYLAND_DISPLAY=ludrift-bench
    # shellcheck disable=SC2086
    env ${BENCH_ENV:-} "$GUI" "$@" >"$BENCH/gui.log" 2>&1 &
    gui=$!
    sleep "${BENCH_WAIT:-4}"
    if [[ -n "${BENCH_THEN:-}" ]]; then
        bash -c "$BENCH_THEN" >"$BENCH/then.log" 2>&1 || echo "(exit $?)" >>"$BENCH/then.log"
    fi
    printf '%s\n' 'for (const w of workspace.windowList()) print("WINDOW " + w.caption + " | " + w.resourceClass + " | " + w.frameGeometry.width + "x" + w.frameGeometry.height);' >"$BENCH/list.js"
    id=$(qdbus6 org.kde.KWin /Scripting org.kde.kwin.Scripting.loadScript "$BENCH/list.js" bench-list)
    qdbus6 org.kde.KWin "/Scripting/Script$id" org.kde.kwin.Script.run >/dev/null
    sleep 0.5
    kill "$gui" "$kwin" 2>/dev/null || true
    wait 2>/dev/null || true
    exit 0
fi

root=$(cd "$(dirname "$0")/.." && pwd)
[[ "${1:-}" == "--" ]] && shift

portal_mounted() { [[ "$(findmnt -no FSTYPE /run/user/1000/doc 2>/dev/null || true)" == "fuse.portal" ]]; }
if ! portal_mounted; then
    echo "NOT STARTING: /run/user/1000/doc is already unmounted (not by this bench)." >&2
    echo "Fix: systemctl --user stop xdg-document-portal; (wait for fusermount3 to exit); systemctl --user start xdg-document-portal" >&2
    exit 2
fi

# short path: Unix socket paths can't be longer than 108 bytes
export BENCH=/tmp/claude-1000/lb
rm -rf "$BENCH"
mkdir -p "$BENCH"/{rt,config,data,cache,state}
chmod 700 "$BENCH/rt"
cat >"$BENCH/bus.conf" <<EOF
<!DOCTYPE busconfig PUBLIC "-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd">
<busconfig>
  <type>session</type>
  <listen>unix:dir=$BENCH</listen>
  <policy context="default">
    <allow send_destination="*" eavesdrop="true"/>
    <allow eavesdrop="true"/>
    <allow own="*"/>
  </policy>
</busconfig>
EOF

export XDG_RUNTIME_DIR="$BENCH/rt" XDG_CONFIG_HOME="$BENCH/config" XDG_DATA_HOME="$BENCH/data" \
    XDG_CACHE_HOME="$BENCH/cache" XDG_STATE_HOME="$BENCH/state"
unset WAYLAND_DISPLAY WAYLAND_SOCKET DISPLAY DBUS_SESSION_BUS_ADDRESS
export GUI=${GUI:-$root/target/debug/ludrift-gui}

dbus-run-session --config-file="$BENCH/bus.conf" -- "$0" --inner "$@"

if ! portal_mounted; then
    echo "WARNING: this bench run unmounted /run/user/1000/doc. Fix: systemctl --user stop xdg-document-portal; (wait for fusermount3 to exit); systemctl --user start xdg-document-portal" >&2
    exit 3
fi
if [[ -s "$BENCH/then.log" ]]; then
    echo "--- BENCH_THEN output:"
    cat "$BENCH/then.log"
    echo "---"
fi
if window=$(grep -o 'WINDOW Ludrift | ludrift .*' "$BENCH/kwin.log" | head -1) && [[ -n "$window" ]]; then
    echo "ok: ${window#WINDOW }"
else
    echo "FAILED: no Ludrift window opened. Logs: $BENCH/gui.log, $BENCH/kwin.log" >&2
    exit 1
fi

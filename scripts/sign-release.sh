#!/usr/bin/env bash
# Signs a GitHub release the release workflow published unsigned, from the computer that holds the
# release key: downloads its package and latest.json, signs both, checks them against the key in
# Ludrift's code, and uploads the signatures. Installed Ludrifts update only from a signed release.
#
#   scripts/sign-release.sh v0.1.0          key: ~/.local/share/ludrift-signing/release.key
#                                           (or the text of it in LUDRIFT_RELEASE_KEY)
set -euo pipefail
tag=${1:?usage: scripts/sign-release.sh v<version>}
root=$(cd "$(dirname "$0")/.." && pwd)
repo=${LUDRIFT_REPO:-elpideus/ludrift}
key=${LUDRIFT_RELEASE_KEY_FILE:-$HOME/.local/share/ludrift-signing/release.key}
tool=$root/target/release/ludrift-release
[[ -x "$tool" ]] || tool=$root/target/debug/ludrift-release
[[ -x "$tool" ]] || { echo "Build the tool first: cargo build -p ludrift-update" >&2; exit 1; }
if [[ -z "${LUDRIFT_RELEASE_KEY:-}" ]]; then
    LUDRIFT_RELEASE_KEY=$(cat "$key")
    export LUDRIFT_RELEASE_KEY
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
gh release download "$tag" --repo "$repo" --dir "$work" --pattern 'ludrift-*.tar.gz' --pattern 'latest.json'
cd "$work"
# the manifest must name these very packages
for p in ludrift-*.tar.gz; do
    sum=$(sha256sum "$p" | cut -d' ' -f1)
    grep -q "\"sha256\": \"$sum\"" latest.json || { echo "latest.json doesn't name $p as it is" >&2; exit 1; }
done
"$tool" sign ludrift-*.tar.gz latest.json
for f in ludrift-*.tar.gz latest.json; do "$tool" verify "$f"; done
gh release upload "$tag" --repo "$repo" --clobber ./*.sig
echo "Signed: $tag"

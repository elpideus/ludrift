# Releasing Ludrift

GitHub builds every release; nothing is built or signed by hand.

## The checks

`.github/workflows/checks.yml` runs on every push to `main` and every pull request, on Ubuntu 24.04
(`scripts/ci-deps.sh` installs the system libraries): `cargo fmt --check`, `cargo clippy` with
warnings as errors, and `cargo test`, the whole workspace.

## A release

1. Set the version in `Cargo.toml` (`[workspace.package] version`) and write its section in
   `CHANGELOG.md` (`## 0.2.0 - 2027-01-15`): that section is the release's notes, on GitHub and in
   Ludrift's update notice.
2. Commit, push, and when the checks pass, tag it: `git tag v0.2.0 && git push origin v0.2.0`.
3. `.github/workflows/release.yml` builds the release (`cargo build --release --workspace`), packs
   it (`scripts/package.sh`), writes `latest.json` with `ludrift-release`, signs the package and the
   manifest, checks both signatures against the key in Ludrift's code, and publishes the GitHub
   release with:
   - `ludrift-<version>-linux-x86_64.tar.gz` and its `.sig`
   - `latest.json` and its `.sig`: what installed Ludrifts read to update
   - `SHA256SUMS`

The tag must be `v` and the workspace's version, or the workflow stops. Run by hand (Actions →
Release → Run workflow), it only builds the package and keeps it as the run's artifact: a way to try
a build without releasing.

## The release key

Releases are signed with minisign (Ed25519). The public half is `PUBLIC_KEY` in
`crates/ludrift-update/src/release.rs`; the secret half is the repository's Actions secret
`LUDRIFT_RELEASE_KEY` (the text of `release.key`), and a copy is kept in
`~/.local/share/ludrift-signing/release.key`. A new key pair:
`ludrift-release new-key DIR`. Changing the key means a release whose Ludrift holds the new public
key, signed with the old one, so installed Ludrifts can still take it.

## Trying an update locally

`LUDRIFT_UPDATE_URL` points the checks at another manifest (`file://` or `https://`); its signature
is still checked against the release key (a debug build takes another key from
`LUDRIFT_UPDATE_PUBKEY`), and a debug window looks after `LUDRIFT_UPDATE_FIRST_SECS` instead of three
minutes. Do it in a home folder of its own (`HOME=…`, `LUDRIFT_RUNTIME_DIR=…`), with
`scripts/package.sh target/debug` and `ludrift-release manifest`/`sign`.

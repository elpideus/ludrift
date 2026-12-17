//! A release as the update checks see it: `latest.json`, the manifest every GitHub release of
//! Ludrift carries, signed beside it (`latest.json.sig`, minisign). It names the version, its notes,
//! and a package per platform with its size and SHA-256: the package is trusted through the signed
//! manifest.

use serde::{Deserialize, Serialize};
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// The repository Ludrift is released from.
pub const REPOSITORY: &str = "https://github.com/elpideus/ludrift";

/// The newest release's manifest: GitHub's address for a file of the latest release (drafts and
/// pre-releases are never "latest").
pub const MANIFEST_URL: &str =
    "https://github.com/elpideus/ludrift/releases/latest/download/latest.json";

/// The key releases are signed with (minisign, Ed25519; its secret half is the repository's
/// LUDRIFT_RELEASE_KEY). A manifest that doesn't verify against it is never used.
pub const PUBLIC_KEY: &str = "RWTuD6EXRb9QvMtLG/NzweoKZ/SXkdP8U92MpdDPnlr+vaSISscJe5U9";

/// The manifest.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Manifest {
    pub version: String,
    /// When it was released (YYYY-MM-DD).
    #[serde(default)]
    pub date: String,
    /// What's new, as the changelog says it (Markdown).
    #[serde(default)]
    pub notes: String,
    /// A package per platform ([`platform`]).
    pub packages: BTreeMap<String, Package>,
}

/// One platform's package: a `.tar.gz` of the folder `install.sh` installs.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Package {
    pub url: String,
    pub sha256: String,
    pub size: u64,
}

/// This build's platform, as packages are named: `linux-x86_64`.
pub fn platform() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// Checks a minisign signature (the `.sig` file's text) of `data` against a public key (base64).
pub fn verify(data: &[u8], signature: &str, key: &str) -> Result<(), String> {
    let key = minisign_verify::PublicKey::from_base64(key).map_err(|e| format!("the key: {e}"))?;
    let sig = minisign_verify::Signature::decode(signature)
        .map_err(|e| format!("the release's signature doesn't read: {e}"))?;
    key.verify(data, &sig, false)
        .map_err(|_| "the release's signature doesn't match Ludrift's key".to_string())
}

/// The manifest, once its signature verifies.
pub fn parse(data: &[u8], signature: &str, key: &str) -> Result<Manifest, String> {
    verify(data, signature, key)?;
    let manifest: Manifest = serde_json::from_slice(data)
        .map_err(|e| format!("the release's manifest doesn't read: {e}"))?;
    if parts(&manifest.version).is_none() {
        return Err(format!(
            "the release's version doesn't read: {}",
            manifest.version
        ));
    }
    Ok(manifest)
}

/// A version's parts: 0.1.0 → (0, 1, 0, ""), 0.2.0-rc.1 → (0, 2, 0, "rc.1"). A leading `v` is
/// allowed (tags).
fn parts(v: &str) -> Option<(u64, u64, u64, &str)> {
    let v = v.trim().trim_start_matches('v');
    let (numbers, pre) = v.split_once('-').unwrap_or((v, ""));
    let mut n = numbers.split('.').map(|p| p.parse::<u64>().ok());
    let parts = (n.next()??, n.next()??, n.next()??, pre);
    n.next().is_none().then_some(parts)
}

/// Compares two versions; a pre-release comes before its release. None: one doesn't read.
pub fn compare(a: &str, b: &str) -> Option<Ordering> {
    let (a, b) = (parts(a)?, parts(b)?);
    Some((a.0, a.1, a.2).cmp(&(b.0, b.1, b.2)).then_with(|| {
        match (a.3.is_empty(), b.3.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => a.3.cmp(b.3),
        }
    }))
}

/// Whether `a` is a newer version than `than`.
pub fn newer(a: &str, than: &str) -> bool {
    compare(a, than) == Some(Ordering::Greater)
}

/// The section of a changelog (`## 0.1.0` … up to the next `## `) for a version: a release's notes.
pub fn notes_of(changelog: &str, version: &str) -> Option<String> {
    let mut lines = changelog.lines();
    lines.by_ref().find(|l| {
        l.strip_prefix("## ")
            .map(|h| h.trim().trim_start_matches(['[', 'v']))
            .is_some_and(|h| {
                h.split([' ', ']'])
                    .next()
                    .is_some_and(|v| v.trim_start_matches('v') == version)
            })
    })?;
    let body: Vec<&str> = lines.take_while(|l| !l.starts_with("## ")).collect();
    Some(body.join("\n").trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn signed(data: &[u8]) -> (String, String) {
        let pair = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
            .unwrap();
        let sig = minisign::sign(None, &pair.sk, std::io::Cursor::new(data), None, None).unwrap();
        (pair.pk.to_base64(), sig.into_string())
    }

    #[test]
    fn versions_compare_by_their_numbers() {
        assert!(newer("0.1.1", "0.1.0"));
        assert!(newer("0.10.0", "0.9.9"));
        assert!(newer("1.0.0", "0.99.99"));
        assert!(!newer("0.1.0", "0.1.0"));
        assert!(!newer("0.1.0", "0.1.1"));
        assert!(newer("v0.2.0", "0.1.0"), "tags have a v");
        assert!(
            newer("0.2.0", "0.2.0-rc.1"),
            "a release comes after its pre-releases"
        );
        assert!(newer("0.2.0-rc.2", "0.2.0-rc.1"));
        assert!(!newer("garbage", "0.1.0"));
        assert!(!newer("0.1", "0.0.9"), "three numbers");
    }

    #[test]
    fn a_manifest_is_used_only_when_signed() {
        let data = br#"{"version":"0.2.0","date":"2027-01-02","notes":"New.","packages":{"linux-x86_64":{"url":"https://example.org/l.tar.gz","sha256":"ab","size":3}}}"#;
        let (key, sig) = signed(data);
        let m = parse(data, &sig, &key).unwrap();
        assert_eq!(m.version, "0.2.0");
        assert_eq!(m.packages["linux-x86_64"].size, 3);
        // another key, or changed data: refused
        let (other, _) = signed(b"x");
        assert!(parse(data, &sig, &other).is_err());
        let changed = String::from_utf8_lossy(data).replace("0.2.0", "9.9.9");
        assert!(parse(changed.as_bytes(), &sig, &key).is_err());
        // signed, but its version doesn't read
        let bad = br#"{"version":"new","packages":{}}"#;
        let (key, sig) = signed(bad);
        assert!(parse(bad, &sig, &key).is_err());
    }

    #[test]
    fn the_release_key_reads() {
        assert!(minisign_verify::PublicKey::from_base64(PUBLIC_KEY).is_ok());
    }

    #[test]
    fn notes_are_the_versions_section() {
        let log = "# Changelog\n\n## 0.2.0 - 2027-01-02\n\n- New things.\n- More.\n\n## [0.1.0]\n\nFirst.\n";
        assert_eq!(
            notes_of(log, "0.2.0").as_deref(),
            Some("- New things.\n- More.")
        );
        assert_eq!(notes_of(log, "0.1.0").as_deref(), Some("First."));
        assert_eq!(notes_of(log, "0.3.0"), None);
    }

    #[test]
    fn platforms_are_named_like_packages() {
        assert!(platform().starts_with("linux-"));
    }
}

//! `ludrift-release`: what the release workflow runs to sign a release (never shipped in it).
//!
//!     ludrift-release new-key DIR                  makes DIR/release.key (secret) and release.pub;
//!                                                  prints the public key, as Ludrift's code holds it
//!     ludrift-release notes VERSION CHANGELOG      that version's section of the changelog
//!     ludrift-release manifest VERSION DATE NOTES BASE_URL PACKAGE...
//!                                                  latest.json for those packages (NOTES: a file),
//!                                                  each at BASE_URL/<its name>
//!     ludrift-release sign FILE...                 FILE.sig, with the secret key in
//!                                                  LUDRIFT_RELEASE_KEY (the text of release.key)
//!     ludrift-release verify FILE [KEY]            checks FILE.sig (KEY: the release key)

use ludrift_update::release::{self, Manifest, Package};
use std::path::Path;
use std::process::ExitCode;

const USAGE: &str = "usage: ludrift-release new-key DIR | notes VERSION CHANGELOG | manifest VERSION DATE NOTES BASE_URL PACKAGE... | sign FILE... | verify FILE [KEY]\n";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["new-key", dir] => new_key(Path::new(dir)),
        ["notes", version, changelog] => std::fs::read_to_string(changelog)
            .map_err(|e| format!("{changelog}: {e}"))
            .and_then(|log| {
                release::notes_of(&log, version)
                    .filter(|n| !n.is_empty())
                    .ok_or_else(|| format!("{changelog} has no section for {version}"))
            }),
        ["manifest", version, date, notes, base, packages @ ..] if !packages.is_empty() => {
            manifest(version, date, Path::new(notes), base, packages)
        }
        ["sign", files @ ..] if !files.is_empty() => sign(files),
        ["verify", file] => verify(Path::new(file), release::PUBLIC_KEY),
        ["verify", file, key] => verify(Path::new(file), key),
        _ => {
            eprint!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(out) => {
            println!("{out}");
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("ludrift-release: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The key pair releases are signed with. Never replaces one.
fn new_key(dir: &Path) -> Result<String, String> {
    use std::io::Write as _;
    use std::os::unix::fs::OpenOptionsExt as _;
    let secret = dir.join("release.key");
    if secret.exists() {
        return Err(format!("{} is already there", secret.display()));
    }
    std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let pair = minisign::KeyPair::generate_unencrypted_keypair(minisign::KeyAlgorithm::Ed25519)
        .map_err(|e| e.to_string())?;
    let sk = pair
        .sk
        .to_box(Some("Ludrift releases: secret key"))
        .map_err(|e| e.to_string())?
        .into_string();
    let pk = pair.pk.to_box().map_err(|e| e.to_string())?.into_string();
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&secret)
        .and_then(|mut f| f.write_all(sk.as_bytes()))
        .map_err(|e| format!("{}: {e}", secret.display()))?;
    std::fs::write(dir.join("release.pub"), pk).map_err(|e| e.to_string())?;
    Ok(pair.pk.to_base64())
}

fn sha256(path: &Path) -> Result<(String, u64), String> {
    use sha2::Digest as _;
    let data = std::fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    let sum = sha2::Sha256::digest(&data);
    Ok((
        sum.iter().map(|b| format!("{b:02x}")).collect(),
        data.len() as u64,
    ))
}

/// latest.json: packages are named `ludrift-<version>-<platform>.tar.gz`.
fn manifest(
    version: &str,
    date: &str,
    notes: &Path,
    base: &str,
    packages: &[&str],
) -> Result<String, String> {
    if release::compare(version, version).is_none() {
        return Err(format!("not a version: {version}"));
    }
    let notes = std::fs::read_to_string(notes).map_err(|e| format!("{}: {e}", notes.display()))?;
    let mut m = Manifest {
        version: version.into(),
        date: date.into(),
        notes: notes.trim().into(),
        packages: Default::default(),
    };
    let prefix = format!("ludrift-{version}-");
    for p in packages {
        let path = Path::new(p);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| format!("{p}: no name"))?;
        let platform = name
            .strip_prefix(&prefix)
            .and_then(|n| n.strip_suffix(".tar.gz"))
            .ok_or_else(|| format!("{name} isn't named {prefix}<platform>.tar.gz"))?;
        let (sha256, size) = sha256(path)?;
        m.packages.insert(
            platform.into(),
            Package {
                url: format!("{}/{name}", base.trim_end_matches('/')),
                sha256,
                size,
            },
        );
    }
    serde_json::to_string_pretty(&m).map_err(|e| e.to_string())
}

fn sign(files: &[&str]) -> Result<String, String> {
    // GitHub passes a secret that doesn't exist as an empty variable
    let key = std::env::var("LUDRIFT_RELEASE_KEY")
        .ok()
        .filter(|k| !k.trim().is_empty())
        .ok_or("LUDRIFT_RELEASE_KEY isn't set (the text of release.key)")?;
    let sk = minisign::SecretKeyBox::from_string(key.trim())
        .and_then(|b| b.into_unencrypted_secret_key())
        .map_err(|e| format!("LUDRIFT_RELEASE_KEY: {e}"))?;
    let mut out = Vec::new();
    for file in files {
        let data = std::fs::read(file).map_err(|e| format!("{file}: {e}"))?;
        let name = Path::new(file)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("file");
        let sig = minisign::sign(
            None,
            &sk,
            std::io::Cursor::new(data),
            Some(&format!("file:{name}")),
            Some("signed by Ludrift's release workflow"),
        )
        .map_err(|e| e.to_string())?;
        let to = format!("{file}.sig");
        std::fs::write(&to, sig.into_string()).map_err(|e| format!("{to}: {e}"))?;
        out.push(to);
    }
    Ok(out.join("\n"))
}

fn verify(file: &Path, key: &str) -> Result<String, String> {
    let data = std::fs::read(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let sig_path = format!("{}.sig", file.display());
    let sig = std::fs::read_to_string(&sig_path).map_err(|e| format!("{sig_path}: {e}"))?;
    release::verify(&data, &sig, key)?;
    Ok(format!("{}: signed with the release key", file.display()))
}

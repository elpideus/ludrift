//! Lists the window's translations (`locales/<language>/*.ftl`) for `src/i18n.rs`, which builds them
//! in: a file added there needs no change anywhere else.

use std::path::Path;

fn main() {
    let dir = Path::new(&std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("locales");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files = Vec::new();
    let mut languages: Vec<_> = std::fs::read_dir(&dir)
        .map(|r| r.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    languages.sort();
    for language in languages.iter().filter(|p| p.is_dir()) {
        println!("cargo:rerun-if-changed={}", language.display());
        let code = language.file_name().unwrap().to_string_lossy().to_string();
        let mut ftl: Vec<_> = std::fs::read_dir(language)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "ftl"))
            .collect();
        ftl.sort();
        for f in ftl {
            println!("cargo:rerun-if-changed={}", f.display());
            files.push(format!(
                "({code:?}, include_str!({:?})),",
                f.display().to_string()
            ));
        }
    }
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("locales.rs");
    let text = format!(
        "/// Every translation file: its language and text.\npub static FILES: &[(&str, &str)] = &[\n{}\n];\n",
        files.join("\n")
    );
    std::fs::write(out, text).unwrap();
}

//! Installers made with NSIS: run by themselves they take only the folder; their size and license
//! are written in them.

use crate::{Kind, Look, pe, plain_text};
use nsis::NsisInstaller;
use nsis::nsis::page::{PF_LICENSE_STREAM, PageType};
use std::path::Path;

/// What every one carries after its program part.
const MARK: &[u8] = b"\xEF\xBE\xAD\xDENullsoftInst";
/// Version 1's.
const OLD_MARK: &[u8] = b"\xEF\xBE\xAD\xDEnsisinstall";

/// The most of one that is unpacked to read it.
const MOST: usize = 256 * 1024 * 1024;

/// `None`: it isn't one.
pub fn look(file: &Path, bytes: &[u8]) -> Option<Look> {
    // its mark is after the program part, which is small
    let near = &bytes[..bytes.len().min(8 * 1024 * 1024)];
    pe::find(near, MARK).or_else(|| pe::find(near, OLD_MARK))?;
    let mut look = Look::new(file, Kind::Nsis, String::new());
    let Ok(installer) = NsisInstaller::builder(bytes)
        .max_decompressed_size(MOST)
        .parse()
    else {
        return Some(look);
    };
    if installer.is_uninstaller() {
        return None;
    }
    let kilobytes: u64 = installer
        .sections()
        .flatten()
        .filter(|s| !s.is_section_group() && !s.is_section_group_end() && s.is_selected())
        .filter_map(|s| u64::try_from(s.size_kb()).ok())
        .sum();
    look.size_bytes = Some(kilobytes * 1024).filter(|n| *n > 0);
    look.license = license(&installer);
    Some(look)
}

/// The text of its license page, in its first language.
fn license(installer: &NsisInstaller) -> Option<String> {
    let table = installer.lang_tables().flatten().next()?;
    installer
        .pages()
        .flatten()
        .filter(|p| p.page_type() == PageType::License && p.flags() & PF_LICENSE_STREAM == 0)
        .find_map(|p| {
            // the page's second parameter is its text
            let read = installer.read_string(p.parms()[1]).ok()?;
            let text = installer.resolve_lang_strings(&read, &table).ok()?;
            // its first letter tells RTF from plain text
            Some(plain_text(
                text.to_string().trim_start_matches(char::is_control),
            ))
        })
        .filter(|t| t.len() > 20 && !t.starts_with('$'))
}

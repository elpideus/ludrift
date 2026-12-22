//! What a Windows program says about itself: its sections and its version resource.

/// The texts of a program's version resource.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VersionInfo {
    pub product: Option<String>,
    pub description: Option<String>,
    pub company: Option<String>,
    pub version: Option<String>,
    pub original_name: Option<String>,
    pub internal_name: Option<String>,
}

/// A section: its name, and where its bytes are in the file.
struct Section<'a> {
    name: &'a [u8],
    at: usize,
    size: usize,
}

fn u16_at(b: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(b: &[u8], at: usize) -> Option<usize> {
    let n = u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?);
    usize::try_from(n).ok()
}

fn sections(b: &[u8]) -> Vec<Section<'_>> {
    let read = || {
        let pe = u32_at(b, 0x3c)?;
        (b.get(pe..pe.checked_add(4)?)? == b"PE\0\0").then_some(())?;
        let count = usize::from(u16_at(b, pe + 6)?);
        let optional = usize::from(u16_at(b, pe + 20)?);
        let first = pe + 24 + optional;
        Some(
            (0..count)
                .map_while(|i| {
                    let at = first + i * 40;
                    let name = b.get(at..at + 8)?;
                    let end = name.iter().position(|c| *c == 0).unwrap_or(8);
                    Some(Section {
                        name: &name[..end],
                        size: u32_at(b, at + 16)?,
                        at: u32_at(b, at + 20)?,
                    })
                })
                .collect(),
        )
    };
    read().unwrap_or_default()
}

pub fn has_section(b: &[u8], name: &str) -> bool {
    sections(b).iter().any(|s| s.name == name.as_bytes())
}

/// The version resource's texts. They're found by their names inside the resource section, as
/// `length, value length, type, name, value` (each part on 4 bytes).
pub fn version_info(b: &[u8]) -> VersionInfo {
    let Some(resources) = sections(b)
        .into_iter()
        .find(|s| s.name == b".rsrc")
        .and_then(|s| b.get(s.at..s.at.checked_add(s.size)?.min(b.len())))
    else {
        return VersionInfo::default();
    };
    // only the version resource: a program's own texts can have these words too
    let start = find(resources, &utf16("VS_VERSION_INFO"));
    let Some(block) = start.map(|i| &resources[i..resources.len().min(i + 64 * 1024)]) else {
        return VersionInfo::default();
    };
    // the names are aligned from the resource's own start, 6 bytes before its name
    let text = |key: &str| {
        let mut name = utf16(key);
        name.extend([0, 0]);
        let at = find(block, &name)?;
        let words = usize::from(u16_at(block, at.checked_sub(4)?)?);
        let value = (at + 6 + name.len()).next_multiple_of(4) - 6;
        let raw = block.get(value..(value + words * 2).min(block.len()))?;
        let units: Vec<u16> = raw
            .as_chunks::<2>()
            .0
            .iter()
            .map(|c| u16::from_le_bytes(*c))
            .take_while(|u| *u != 0)
            .collect();
        let text = String::from_utf16_lossy(&units).trim().to_string();
        (!text.is_empty()).then_some(text)
    };
    VersionInfo {
        product: text("ProductName"),
        description: text("FileDescription"),
        company: text("CompanyName"),
        version: text("ProductVersion").or_else(|| text("FileVersion")),
        original_name: text("OriginalFilename"),
        internal_name: text("InternalName"),
    }
}

fn utf16(s: &str) -> Vec<u8> {
    s.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// Where `what` is in `b`.
pub fn find(b: &[u8], what: &[u8]) -> Option<usize> {
    let first = *what.first()?;
    let mut from = 0;
    while let Some(i) = b.get(from..)?.iter().position(|c| *c == first) {
        let at = from + i;
        if b[at..].starts_with(what) {
            return Some(at);
        }
        from = at + 1;
    }
    None
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A program with one resource section holding a version resource with these texts.
    pub(crate) fn program(texts: &[(&str, &str)], section: &str) -> Vec<u8> {
        let mut res: Vec<u8> = vec![0; 16];
        let head = res.len();
        let pad = |r: &mut Vec<u8>| {
            while !(r.len() - head).is_multiple_of(4) {
                r.push(0);
            }
        };
        res.extend([0, 0, 0, 0, 0, 0]);
        res.extend(utf16("VS_VERSION_INFO"));
        res.extend([0, 0]);
        pad(&mut res);
        for (k, v) in texts {
            let words = v.encode_utf16().count() as u16 + 1;
            res.extend([0, 0]);
            res.extend(words.to_le_bytes());
            res.extend([1, 0]);
            res.extend(utf16(k));
            res.extend([0, 0]);
            pad(&mut res);
            res.extend(utf16(v));
            res.extend([0, 0]);
            pad(&mut res);
        }
        let mut b = vec![0u8; 0x200];
        b[..2].copy_from_slice(b"MZ");
        b[0x3c] = 0x80;
        b[0x80..0x84].copy_from_slice(b"PE\0\0");
        b[0x86] = 1;
        let at = 0x80 + 24;
        b[at..at + section.len()].copy_from_slice(section.as_bytes());
        b[at + 16..at + 20].copy_from_slice(&(res.len() as u32).to_le_bytes());
        b[at + 20..at + 24].copy_from_slice(&0x200u32.to_le_bytes());
        b.extend(res);
        b
    }

    #[test]
    fn a_program_says_its_name() {
        let b = program(
            &[
                ("CompanyName", "Pixel"),
                ("FileDescription", "Cave Story"),
                ("ProductName", "Cave Story+"),
                ("ProductVersion", "1.0"),
            ],
            ".rsrc",
        );
        let v = version_info(&b);
        assert_eq!(v.product.as_deref(), Some("Cave Story+"));
        assert_eq!(v.description.as_deref(), Some("Cave Story"));
        assert_eq!(v.company.as_deref(), Some("Pixel"));
        assert_eq!(v.version.as_deref(), Some("1.0"));
        assert_eq!(v.original_name, None);
        assert!(has_section(&b, ".rsrc") && !has_section(&b, ".wixburn"));
    }

    #[test]
    fn a_damaged_program_says_nothing() {
        let whole = program(&[("ProductName", "X")], ".rsrc");
        for cut in [0, 2, 0x3e, 0x82, 0x99, 0x201, whole.len() - 1] {
            let _ = version_info(&whole[..cut]);
        }
        assert_eq!(version_info(b"MZ"), VersionInfo::default());
    }
}

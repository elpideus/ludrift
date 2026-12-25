//! Codes that give a game: from a shop, a bundle, a box. A store says where its codes are redeemed
//! ([`crate::Store::redeems`]) and redeems them ([`crate::Store::redeem`]); `codes.redeem` is the
//! action.

use serde::{Deserialize, Serialize};

/// Where a store's codes are redeemed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Redeems {
    /// In Ludrift.
    Here,
    /// On a page of the store's, by a person: it checks that nobody automates it.
    Page,
}

/// What came of a code.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Redeemed {
    /// What it gave, as the store calls it. Empty: the store didn't say.
    pub items: Vec<String>,
    /// It isn't redeemed yet: this page of the store's does it, with the code filled in.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub page: Option<String>,
    /// It gives money for the store's wallet, not a game (its `page` redeems it).
    pub wallet: bool,
    /// The store never answered: the code may have worked.
    pub unsure: bool,
}

impl Redeemed {
    /// For the store's own page.
    pub fn on_page(page: String) -> Redeemed {
        Redeemed {
            page: Some(page),
            ..Redeemed::default()
        }
    }
}

/// A code as it's sent: what was pasted without what came along with it (spaces, line ends, quotes).
/// None: it can't be one.
pub fn tidy(typed: &str) -> Option<String> {
    let code = typed
        .trim_matches(|c: char| c.is_whitespace() || "\"'“”‘’`<>".contains(c))
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    let fits = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == ' ';
    let long = code.chars().filter(char::is_ascii_alphanumeric).count();
    ((4..=64).contains(&long) && code.chars().all(fits)).then_some(code)
}

/// Which store a code is from, by its shape: Steam's have three or five groups of five, Epic's have
/// four, GOG's have eighteen signs. None: it doesn't tell.
pub fn store_of(code: &str) -> Option<&'static str> {
    let groups: Vec<usize> = code.split('-').map(|g| g.trim().len()).collect();
    match groups.as_slice() {
        [5, 5, 5] | [5, 5, 5, 5, 5] => Some("steam"),
        [5, 5, 5, 5] => Some("epic"),
        _ => match code.chars().filter(char::is_ascii_alphanumeric).count() {
            // the old ones in boxes: 237ABCDGHJLPRST 23
            17 if code.contains(' ') => Some("steam"),
            18 => Some("gog"),
            _ => None,
        },
    }
}

/// A code in an address: only letters, digits and dashes are let in.
pub fn in_address(code: &str) -> String {
    code.chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pasted_code_is_tidied() {
        let is = |typed: &str, code: &str| assert_eq!(tidy(typed).as_deref(), Some(code));
        is("  AAAAA-BBBBB-CCCCC\n", "AAAAA-BBBBB-CCCCC");
        is("“AAAAA-BBBBB-CCCCC”", "AAAAA-BBBBB-CCCCC");
        is("237ABCDGHJLPRST  23", "237ABCDGHJLPRST 23");
        for no in [
            "",
            "  ",
            "ABC",
            "https://example.com/a",
            "a?b=ccccc",
            "ççççç",
        ] {
            assert_eq!(tidy(no), None, "{no}");
        }
        assert_eq!(tidy(&"A".repeat(65)), None);
    }

    #[test]
    fn a_codes_shape_tells_its_store() {
        for (code, store) in [
            ("AAAAA-BBBBB-CCCCC", Some("steam")),
            ("AAAAA-BBBBB-CCCCC-DDDDD-EEEEE", Some("steam")),
            ("237ABCDGHJLPRST 23", Some("steam")),
            ("AAAAA-BBBBB-CCCCC-DDDDD", Some("epic")),
            ("ABCDEF0123456789AB", Some("gog")),
            ("ABCDE-F012-3456-789AB", Some("gog")),
            ("AAAAA-BBBBB", None),
            ("SUMMER2026", None),
        ] {
            assert_eq!(store_of(code), store, "{code}");
        }
    }

    #[test]
    fn only_a_codes_own_signs_go_into_an_address() {
        assert_eq!(in_address("AB-12 &x=/?#%"), "AB-12x");
    }
}

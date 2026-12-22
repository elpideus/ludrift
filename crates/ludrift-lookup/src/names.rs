//! Games' names: whether two are the same game's, and how one is written to search for it.

/// A name's letters and digits only, in lowercase: `SilverPalace` and `Silver Palace™` are the same.
pub fn key(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Both name the same game. Only the whole name counts: "League of Legends: Wild Rift" is another
/// game than "League of Legends".
pub fn same(a: &str, b: &str) -> bool {
    let key_a = key(a);
    !key_a.is_empty() && key_a == key(b)
}

/// What to search for: the name in words as people write it, then as it is. Installers and folders
/// write names in one word, and a search for "SilverPalace" finds nothing; nor does one for
/// "Rocket League®", so the signs stores put after names go.
pub fn searches(name: &str) -> Vec<String> {
    let plain = name
        .replace(['™', '®', '©', '℠'], " ")
        .replace(['’', '‘'], "'");
    let as_is = plain.split_whitespace().collect::<Vec<_>>().join(" ");
    let mut out = vec![in_words(&as_is)];
    if !out.contains(&as_is) {
        out.push(as_is);
    }
    out.retain(|s| !s.is_empty());
    out
}

/// A name written in one word, in words: `SilverPalace`, `DOOMEternal`, `Cyberpunk2077`,
/// `Silver_Palace`. One with spaces stays.
fn in_words(name: &str) -> String {
    if name.contains(' ') {
        return name.to_string();
    }
    let chars: Vec<char> = name
        .chars()
        .map(|c| if c == '_' { ' ' } else { c })
        .collect();
    let mut out = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let before = i.checked_sub(1).map(|b| chars[b]);
        let after = chars.get(i + 1);
        let starts_a_word = before.is_some_and(|b| {
            (b.is_lowercase() && c.is_uppercase())
                || (b.is_uppercase() && c.is_uppercase() && after.is_some_and(|a| a.is_lowercase()))
                // a number that ends the name
                || (b.is_alphabetic()
                    && c.is_ascii_digit()
                    && chars[i..].iter().all(char::is_ascii_digit))
        });
        if starts_a_word {
            out.push(' ');
        }
        out.push(c);
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_in_one_word_are_the_same_game() {
        assert!(same("SilverPalace", "Silver Palace™"));
        assert!(same("Honkai: Star Rail", "Honkai Star Rail"));
        assert!(!same("League of Legends", "League of Legends: Wild Rift"));
        assert!(!same("!!!", "???"));
    }

    #[test]
    fn one_word_is_searched_in_words_first() {
        assert_eq!(searches("SilverPalace"), ["Silver Palace", "SilverPalace"]);
        assert_eq!(searches("DOOMEternal")[0], "DOOM Eternal");
        assert_eq!(searches("Cyberpunk2077")[0], "Cyberpunk 2077");
        assert_eq!(searches("Silver_Palace")[0], "Silver Palace");
        assert_eq!(searches("Left4Dead"), ["Left4Dead"]);
        assert_eq!(searches("NBA2K"), ["NBA2K"]);
        assert_eq!(searches("  The  LongDark "), ["The LongDark"]);
        assert_eq!(searches("osu!"), ["osu!"]);
        assert_eq!(searches("Rocket League®"), ["Rocket League"]);
        assert_eq!(
            searches("Tom Clancy’s Rainbow Six® Siege"),
            ["Tom Clancy's Rainbow Six Siege"]
        );
        assert!(searches(" ").is_empty());
    }
}

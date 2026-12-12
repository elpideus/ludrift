//! A rough performance score for common graphics cards, to compare a PC's card with a game's
//! requirements. GTX 1060 = 100. The numbers are approximate (relative gaming performance at
//! 1080p, rounded); the page says the hardware part is an estimate.

/// (name as stores and drivers write it, score).
const TABLE: &[(&str, u32)] = &[
    // NVIDIA, older
    ("8800 gt", 10),
    ("9800 gt", 12),
    ("gtx 260", 15),
    ("gtx 460", 25),
    ("gtx 550 ti", 22),
    ("gtx 560", 30),
    ("gtx 560 ti", 33),
    ("gtx 570", 35),
    ("gtx 580", 40),
    ("gtx 650", 25),
    ("gtx 650 ti", 32),
    ("gtx 660", 45),
    ("gtx 660 ti", 52),
    ("gtx 670", 60),
    ("gtx 680", 65),
    ("gtx 750", 35),
    ("gtx 750 ti", 40),
    ("gtx 760", 55),
    ("gtx 770", 68),
    ("gtx 780", 78),
    ("gtx 780 ti", 88),
    ("gtx 950", 55),
    ("gtx 960", 65),
    ("gtx 970", 95),
    ("gtx 980", 110),
    ("gtx 980 ti", 135),
    ("gt 1030", 25),
    ("gtx 1050", 55),
    ("gtx 1050 ti", 68),
    ("gtx 1060", 100),
    ("gtx 1070", 135),
    ("gtx 1070 ti", 150),
    ("gtx 1080", 165),
    ("gtx 1080 ti", 210),
    ("gtx 1630", 45),
    ("gtx 1650", 80),
    ("gtx 1650 super", 100),
    ("gtx 1660", 115),
    ("gtx 1660 super", 128),
    ("gtx 1660 ti", 130),
    // NVIDIA RTX
    ("rtx 2060", 150),
    ("rtx 2060 super", 175),
    ("rtx 2070", 185),
    ("rtx 2070 super", 205),
    ("rtx 2080", 220),
    ("rtx 2080 super", 230),
    ("rtx 2080 ti", 270),
    ("rtx 3050", 140),
    ("rtx 3060", 190),
    ("rtx 3060 ti", 235),
    ("rtx 3070", 260),
    ("rtx 3070 ti", 275),
    ("rtx 3080", 320),
    ("rtx 3080 ti", 350),
    ("rtx 3090", 360),
    ("rtx 3090 ti", 390),
    ("rtx 4060", 230),
    ("rtx 4060 ti", 270),
    ("rtx 4070", 335),
    ("rtx 4070 super", 380),
    ("rtx 4070 ti", 400),
    ("rtx 4070 ti super", 425),
    ("rtx 4080", 480),
    ("rtx 4080 super", 490),
    ("rtx 4090", 620),
    ("rtx 5060", 270),
    ("rtx 5060 ti", 310),
    ("rtx 5070", 400),
    ("rtx 5070 ti", 480),
    ("rtx 5080", 540),
    ("rtx 5090", 760),
    // AMD, older
    ("hd 4850", 14),
    ("hd 5770", 20),
    ("hd 6870", 28),
    ("hd 7750", 30),
    ("hd 7770", 35),
    ("hd 7850", 50),
    ("hd 7870", 58),
    ("hd 7950", 65),
    ("hd 7970", 75),
    ("r7 260x", 40),
    ("r7 370", 50),
    ("r9 270", 52),
    ("r9 270x", 58),
    ("r9 280", 68),
    ("r9 280x", 75),
    ("r9 290", 95),
    ("r9 290x", 100),
    ("r9 380", 70),
    ("r9 390", 105),
    ("r9 390x", 110),
    ("r9 fury", 125),
    // AMD RX
    ("rx 460", 45),
    ("rx 470", 85),
    ("rx 480", 95),
    ("rx 550", 30),
    ("rx 560", 50),
    ("rx 570", 90),
    ("rx 580", 100),
    ("rx 590", 108),
    ("rx vega 56", 140),
    ("rx vega 64", 155),
    ("rx 5500 xt", 100),
    ("rx 5600 xt", 145),
    ("rx 5700", 165),
    ("rx 5700 xt", 185),
    ("rx 6400", 65),
    ("rx 6500 xt", 75),
    ("rx 6600", 165),
    ("rx 6600 xt", 185),
    ("rx 6650 xt", 195),
    ("rx 6700", 215),
    ("rx 6700 xt", 235),
    ("rx 6750 xt", 245),
    ("rx 6800", 300),
    ("rx 6800 xt", 345),
    ("rx 6900 xt", 370),
    ("rx 6950 xt", 390),
    ("rx 7600", 200),
    ("rx 7600 xt", 210),
    ("rx 7700 xt", 290),
    ("rx 7800 xt", 350),
    ("rx 7900 gre", 380),
    ("rx 7900 xt", 450),
    ("rx 7900 xtx", 510),
    ("rx 9060 xt", 280),
    ("rx 9070", 450),
    ("rx 9070 xt", 500),
    // Intel
    ("arc a380", 70),
    ("arc a580", 150),
    ("arc a750", 170),
    ("arc a770", 185),
    ("arc b570", 190),
    ("arc b580", 215),
    ("hd graphics", 15),
    ("uhd graphics", 25),
    ("iris xe", 35),
    // integrated AMD and handhelds
    ("radeon 680m", 65),
    ("radeon 780m", 80),
    ("steam deck", 45),
];

/// Words after a model number that make it another card ("GTX 1660" + "Ti").
const SUFFIXES: [&str; 6] = ["ti", "super", "xt", "xtx", "gre", "x"];

/// Lower case words, letters and digits apart: "RTX3060Ti" → rtx 3060 ti, "R9 290X" → r 9 290 x.
fn words(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut digits = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        if c.is_ascii_alphanumeric() {
            let d = c.is_ascii_digit();
            if !word.is_empty() && d != digits {
                out.push(std::mem::take(&mut word));
            }
            digits = d;
            word.push(c);
        } else if !word.is_empty() {
            out.push(std::mem::take(&mut word));
        }
    }
    if !word.is_empty() {
        out.push(word);
    }
    out
}

/// A card named in a text: (where, its name in the table, its score).
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub at: usize,
    pub name: &'static str,
    pub score: u32,
}

/// Every card of the table named in a text, in the text's order.
pub fn find(text: &str) -> Vec<Found> {
    let text = words(text);
    let mut found = Vec::new();
    for &(name, score) in TABLE {
        let entry = words(name);
        if entry.is_empty() || entry.len() > text.len() {
            continue;
        }
        for at in 0..=text.len() - entry.len() {
            if text[at..at + entry.len()] != entry[..] {
                continue;
            }
            // "GTX 1660" isn't a "GTX 1660 Ti"
            if text
                .get(at + entry.len())
                .is_some_and(|next| SUFFIXES.contains(&next.as_str()))
            {
                continue;
            }
            found.push(Found { at, name, score });
        }
    }
    // a longer name at the same place wins ("rtx 4070 ti super" over "rtx 4070 ti")
    found.sort_by(|a, b| a.at.cmp(&b.at).then(b.name.len().cmp(&a.name.len())));
    found.dedup_by_key(|f| f.at);
    found
}

/// The card a driver or the PCI list names: the first one named (a PCI name listing several
/// models, "RX 6700/6700 XT/6750 XT", gives the first, the most modest).
pub fn card(name: &str) -> Option<Found> {
    find(name).into_iter().next()
}

/// The card a requirement asks for: the most modest of those named (they're alternatives,
/// "GTX 970 / RX 480").
pub fn needed(text: &str) -> Option<Found> {
    find(text).into_iter().min_by_key(|f| f.score)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_found_however_they_are_written() {
        assert_eq!(card("NVIDIA GeForce RTX 3060").unwrap().name, "rtx 3060");
        assert_eq!(
            card("GeForce RTX 3060 Lite Hash Rate").unwrap().name,
            "rtx 3060"
        );
        assert_eq!(card("RTX3060Ti").unwrap().name, "rtx 3060 ti");
        assert_eq!(card("AMD Radeon R9 290X").unwrap().name, "r9 290x");
        assert_eq!(
            card("Radeon RX 6700/6700 XT/6750 XT").unwrap().name,
            "rx 6700"
        );
        assert_eq!(card("RTX 4070 Ti SUPER").unwrap().name, "rtx 4070 ti super");
        assert_eq!(card("UHD Graphics 770").unwrap().name, "uhd graphics");
        assert_eq!(card("Some Unknown Card"), None);
    }

    #[test]
    fn a_requirement_asks_for_the_most_modest_alternative() {
        let n = needed("NVIDIA GeForce GTX 970 4GB / AMD Radeon RX 480 8GB or better").unwrap();
        assert_eq!((n.name, n.score), ("gtx 970", 95));
        assert_eq!(
            needed("GTX 1660 Super or RX 5600 XT").unwrap().name,
            "gtx 1660 super"
        );
        assert_eq!(needed("DirectX 11 compatible graphics"), None);
    }
}

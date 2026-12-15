//! The sellers AllKeyShop and CheapShark name: each one's home page, and whether it is an official
//! store (the publisher's own, or one the publishers authorize) or a key marketplace.

/// What Ludrift knows of a seller.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Seller {
    /// Its home page.
    pub site: &'static str,
    pub official: bool,
}

/// Names as letters and digits only, lowercase (`Gog.com` → `gogcom`), their home page, and
/// whether they're official. Checked against AllKeyShop's pages and CheapShark's store list
/// (December 2026).
const SELLERS: &[(&[&str], &str, bool)] = &[
    // official stores
    (&["steam"], "https://store.steampowered.com", true),
    (&["gog", "gogcom"], "https://www.gog.com", true),
    (
        &["epicgames", "epicgamesstore", "epicstore"],
        "https://store.epicgames.com",
        true,
    ),
    (
        &["humblestore", "humblebundle", "humble"],
        "https://www.humblebundle.com",
        true,
    ),
    (&["fanatical"], "https://www.fanatical.com", true),
    (
        &["greenmangaming", "gmg"],
        "https://www.greenmangaming.com",
        true,
    ),
    (&["gamesplanet"], "https://www.gamesplanet.com", true),
    (&["gamersgate"], "https://www.gamersgate.com", true),
    (&["gamebillet"], "https://www.gamebillet.com", true),
    (&["wingamestore"], "https://www.wingamestore.com", true),
    (&["indiegala"], "https://www.indiegala.com", true),
    (&["allyouplay"], "https://www.allyouplay.com", true),
    (&["dreamgame"], "https://www.dreamgame.com", true),
    (
        &["ubisoftstore", "ubisoft", "ubisoftconnect", "uplay"],
        "https://store.ubisoft.com",
        true,
    ),
    (
        &["battlenet", "blizzardshop", "blizzard"],
        "https://shop.battle.net",
        true,
    ),
    (
        &["xbox", "microsoftstore", "microsoft"],
        "https://www.xbox.com",
        true,
    ),
    (
        &["eaapp", "ea", "eastore", "origin"],
        "https://www.ea.com",
        true,
    ),
    (
        &["rockstar", "rockstarstore", "rockstargames"],
        "https://store.rockstargames.com",
        true,
    ),
    (&["amazon", "amazoncom"], "https://www.amazon.com", true),
    (&["amazonde"], "https://www.amazon.de", true),
    (&["amazonfr"], "https://www.amazon.fr", true),
    (&["amazonit"], "https://www.amazon.it", true),
    (&["amazones"], "https://www.amazon.es", true),
    (
        &["amazonuk", "amazoncouk"],
        "https://www.amazon.co.uk",
        true,
    ),
    (&["muve"], "https://muve.games", true),
    (&["planetplay"], "https://www.planetplay.com", true),
    (&["playerland"], "https://playerland.com", true),
    (&["nuuvem"], "https://www.nuuvem.com", true),
    (&["dlgamer"], "https://www.dlgamer.com", true),
    (&["noctre"], "https://www.noctre.com", true),
    (&["voidu"], "https://www.voidu.com", true),
    (&["2game"], "https://www.2game.com", true),
    (&["gamestop"], "https://www.gamestop.com", true),
    // key marketplaces and resellers
    (&["g2a"], "https://www.g2a.com", false),
    (&["kinguin"], "https://www.kinguin.net", false),
    (&["eneba"], "https://www.eneba.com", false),
    (&["gamivo"], "https://www.gamivo.com", false),
    (&["instantgaming"], "https://www.instant-gaming.com", false),
    (&["cjscdkeys", "cdkeys"], "https://www.cdkeys.com", false),
    (&["loaded"], "https://www.loaded.com", false),
    (&["driffle"], "https://driffle.com", false),
    (&["gameseal"], "https://gameseal.com", false),
    (&["k4g"], "https://k4g.com", false),
    (&["hrk", "hrkgame"], "https://www.hrkgame.com", false),
    (&["mmoga"], "https://www.mmoga.com", false),
    (&["yuplay"], "https://www.yuplay.com", false),
    (&["wyrel"], "https://wyrel.com", false),
    (&["ewwgg", "eww"], "https://eww.gg", false),
    (&["gameboost"], "https://gameboost.com", false),
    (&["gamerall"], "https://gamerall.com", false),
    (&["gamingdragons"], "https://www.gamingdragons.com", false),
    (&["keycense"], "https://www.keycense.com", false),
    (&["lootbar"], "https://lootbar.gg", false),
    (&["difmark"], "https://difmark.com", false),
    (&["gamersoutlet"], "https://www.gamers-outlet.net", false),
    (&["premiumcdkeys"], "https://www.premiumcdkeys.com", false),
];

/// A country or region at the end of a seller's name: `Gamesplanet DE`, `Ubisoft Store EU`.
const REGIONS: &[&str] = &["de", "fr", "uk", "us", "eu", "es", "nl", "it", "pl", "na"];

/// What Ludrift knows of a seller, by the name AllKeyShop or CheapShark gives it.
pub fn known(name: &str) -> Option<Seller> {
    let key: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect();
    let find = |key: &str| {
        SELLERS
            .iter()
            .find(|(names, _, _)| names.contains(&key))
            .map(|&(_, site, official)| Seller { site, official })
    };
    find(&key).or_else(|| {
        // `Xbox DE`, `Dreamgame EU`: the seller without its region
        let words: Vec<&str> = name.split_whitespace().collect();
        let (last, rest) = words.split_last()?;
        if rest.is_empty() || !REGIONS.contains(&last.to_ascii_lowercase().as_str()) {
            return None;
        }
        let key: String = rest
            .concat()
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .map(|c| c.to_ascii_lowercase())
            .collect();
        find(&key)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sellers_by_the_names_the_sources_use() {
        // AllKeyShop's names
        for (name, site, official) in [
            ("Steam", "https://store.steampowered.com", true),
            ("Gog.com", "https://www.gog.com", true),
            ("Gamesplanet UK", "https://www.gamesplanet.com", true),
            ("Ubisoft Store FR", "https://store.ubisoft.com", true),
            ("Xbox IT", "https://www.xbox.com", true),
            ("Amazon.de", "https://www.amazon.de", true),
            ("Battle.net", "https://shop.battle.net", true),
            ("Dreamgame EU", "https://www.dreamgame.com", true),
            ("CJS CDKeys", "https://www.cdkeys.com", false),
            ("eww.gg", "https://eww.gg", false),
            ("Instant Gaming", "https://www.instant-gaming.com", false),
            ("GAMESEAL", "https://gameseal.com", false),
            // CheapShark's names
            ("GreenManGaming", "https://www.greenmangaming.com", true),
            ("Epic Games Store", "https://store.epicgames.com", true),
            ("Humble Store", "https://www.humblebundle.com", true),
            ("IndieGala", "https://www.indiegala.com", true),
            ("Uplay", "https://store.ubisoft.com", true),
        ] {
            assert_eq!(known(name), Some(Seller { site, official }), "{name}");
        }
        assert_eq!(known("Some New Shop"), None);
        assert_eq!(known("EU"), None);
    }
}

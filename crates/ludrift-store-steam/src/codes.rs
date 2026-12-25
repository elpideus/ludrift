//! Redeeming a code on the account signed in to Ludrift's Steam, with nothing of Steam on screen.
//!
//! Steam's interface has a window for it ("Activate a product"). Ludrift asks Steam's servers what
//! that window asks, through the same part of the interface, in the same order: is Steam's Subscriber
//! Agreement accepted as it is now, then the code itself. The code goes to the bridge on its input,
//! never on a command line, and is kept nowhere.

use crate::{bridge, bridge_with, owned, private_net};
use ludrift_core::{Event, Question, Redeemed};
use serde::Deserialize;

const AGREEMENT: &str = "https://store.steampowered.com/subscriber_agreement/english/";

/// What Steam answered.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Answer {
    /// Steam's `EResult`: 1 is OK.
    result: i64,
    /// Steam's `EPurchaseResultDetail`: 0 is nothing to say.
    detail: i64,
    /// What the code is for, by its name on Steam. Also told for some it doesn't take.
    items: Vec<String>,
    /// It was sent, and no answer came: why.
    unsure: Option<String>,
}

/// Redeems a code, then hears which games the account has now.
pub(crate) fn redeem(
    steam: &crate::Instance,
    code: &str,
    emit: &dyn Fn(Event),
    ask: &dyn Fn(&Question) -> bool,
) -> Result<Redeemed, String> {
    owned::after(steam, emit, |private| {
        agree(private, ask)?;
        told(heard(bridge_with(private, &["redeem"], code))?, code)
    })
}

/// What the bridge says of a code. Once it was sent, only Steam's own no is a no: an answer that
/// can't be read, or a bridge that ended without a word, leaves it open.
fn heard(said: Result<String, String>) -> Result<Answer, String> {
    let unsure = |why: &str| Answer {
        unsure: Some(why.into()),
        ..Answer::default()
    };
    match said {
        Ok(said) => Ok(serde_json::from_str(&said).unwrap_or_else(|_| unsure("unreadable"))),
        Err(why) if why.is_empty() => Ok(unsure("it ended")),
        // before the code was sent
        Err(why) => Err(why),
    }
}

/// Steam's agreement comes first, when it changed since the account accepted it.
fn agree(private: &private_net::Private, ask: &dyn Fn(&Question) -> bool) -> Result<(), String> {
    if bridge(private, &["agreed"])? == "yes" {
        return Ok(());
    }
    let accepted = ask(&Question {
        game: "Steam".into(),
        title: "Steam Subscriber Agreement".into(),
        text: crate::license_text(AGREEMENT),
        url: AGREEMENT.into(),
    });
    if !accepted {
        return Err("Steam's agreement wasn't accepted: the code wasn't used.".into());
    }
    bridge(private, &["agree"]).map(|_| ())
}

/// Steam's answer in words.
fn told(a: Answer, code: &str) -> Result<Redeemed, String> {
    let items: Vec<String> = a
        .items
        .iter()
        .map(|n| n.trim().to_string())
        .filter(|n| !n.is_empty())
        .collect();
    let name = items.first().map(String::as_str);
    Err(match (a.detail, a.result) {
        _ if a.unsure.is_some() => {
            return Ok(Redeemed {
                unsure: true,
                ..Redeemed::default()
            });
        }
        (0, 1) => {
            return Ok(Redeemed {
                items,
                ..Redeemed::default()
            });
        }
        // its own time-out
        (4, _) | (0, 16) => {
            return Ok(Redeemed {
                unsure: true,
                items,
                ..Redeemed::default()
            });
        }
        // a code for the wallet
        (50, _) => {
            return Ok(Redeemed {
                wallet: true,
                ..Redeemed::on_page(wallet_page(code))
            });
        }
        (9, _) => match name {
            Some(n) => format!("You already have {n} on Steam. The code wasn't used."),
            None => "You already have what this code gives on Steam. The code wasn't used.".into(),
        },
        (13, _) => match name {
            Some(n) => format!("{n} can't be redeemed in your country. The code wasn't used."),
            None => "This code can't be redeemed in your country. It wasn't used.".into(),
        },
        (14, _) => {
            "Steam doesn't know this code. Look for a typo: I, L and 1, V and Y, 0 and O look alike."
                .into()
        }
        (15, _) => {
            "Another Steam account already used this code. Whoever sold it to you can help.".into()
        }
        (24, _) => {
            "This code adds to a game you don't have on Steam. Get that game first: the code wasn't used."
                .into()
        }
        (36, _) => {
            "This code needs the game played on a PlayStation 3 linked to your Steam account first."
                .into()
        }
        (53, _) | (0, 84) => {
            "Steam takes no more codes from you for now: there were too many tries. Try again later."
                .into()
        }
        (58, _) => {
            "This code wasn't activated at the till. The shop that sold it can do it.".into()
        }
        (0, r) => format!("Steam didn't take the code (error {r}). Try again in a while."),
        (d, _) => format!("Steam didn't take the code (reason {d}). Try again in a while."),
    })
}

fn wallet_page(code: &str) -> String {
    format!(
        "https://store.steampowered.com/account/redeemwalletcode?code={}",
        ludrift_core::codes::in_address(code)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(json: &str) -> Result<Redeemed, String> {
        told(serde_json::from_str(json).unwrap(), "AAAAA-BBBBB-CCCCC")
    }

    #[test]
    fn a_code_that_worked_says_what_it_gave() {
        let r = said(r#"{"result":1,"detail":0,"items":[" Syberia ",""]}"#).unwrap();
        assert_eq!(r.items, ["Syberia"]);
        assert!(!r.unsure && r.page.is_none() && !r.wallet);
    }

    #[test]
    fn a_code_steam_doesnt_take_says_why() {
        for (json, words) in [
            (
                r#"{"result":2,"detail":14}"#,
                "Steam doesn't know this code",
            ),
            (r#"{"result":2,"detail":15}"#, "Another Steam account"),
            (r#"{"result":2,"detail":53}"#, "too many tries"),
            (r#"{"result":84}"#, "too many tries"),
            (
                r#"{"result":2,"detail":9,"items":["Syberia"]}"#,
                "You already have Syberia on Steam",
            ),
            (
                r#"{"result":2,"detail":13,"items":["Syberia"]}"#,
                "Syberia can't be redeemed in your country",
            ),
            (r#"{"result":2,"detail":24}"#, "Get that game first"),
            // never taken for a success: Steam said it isn't
            (r#"{"result":2,"detail":0}"#, "error 2"),
            (r#"{"result":2,"detail":71}"#, "reason 71"),
            ("{}", "error 0"),
        ] {
            let why = said(json).unwrap_err();
            assert!(why.contains(words), "{json}: {why}");
        }
    }

    #[test]
    fn no_answer_isnt_a_no() {
        for json in [
            r#"{"unsure":"Timeout"}"#,
            r#"{"result":2,"detail":4}"#,
            r#"{"result":16}"#,
        ] {
            assert!(said(json).unwrap().unsure, "{json}");
        }
    }

    #[test]
    fn what_cant_be_read_isnt_a_no_either() {
        for said in [Ok("null".into()), Ok("{\"result\":".into()), Err("".into())] {
            assert!(told(heard(said).unwrap(), "A").unwrap().unsure);
        }
        let why = heard(Err("Steam isn't online".into())).unwrap_err();
        assert_eq!(why, "Steam isn't online");
        assert_eq!(heard(Ok(r#"{"detail":14}"#.into())).unwrap().detail, 14);
    }

    #[test]
    fn a_wallet_code_goes_to_steams_page() {
        let r = said(r#"{"result":2,"detail":50}"#).unwrap();
        assert!(r.wallet);
        assert_eq!(
            r.page.as_deref(),
            Some("https://store.steampowered.com/account/redeemwalletcode?code=AAAAA-BBBBB-CCCCC")
        );
    }
}

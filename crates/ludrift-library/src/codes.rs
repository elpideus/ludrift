//! Codes for games: `codes.stores` says which stores have them, `codes.redeem` redeems one and puts
//! what it gave in the library.

use crate::{changed, failed, launch, open, queries};
use ludrift_core::{ActionError, Context, NoInput, Redeemed, Redeems, Registrar, Safety, action};
use ludrift_core::{Store, codes};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A store whose codes can be redeemed.
#[derive(Clone, Debug, Serialize)]
pub struct CodeStore {
    pub store: &'static str,
    pub name: &'static str,
    /// `here`: in Ludrift. `page`: on a page of the store's.
    pub redeems: Redeems,
    /// Nobody is signed in to it in Ludrift.
    pub signed_out: bool,
}

/// What came of a code (`codes.redeem`).
#[derive(Clone, Debug, Serialize)]
pub struct Outcome {
    pub store: &'static str,
    pub name: &'static str,
    #[serde(flatten)]
    pub redeemed: Redeemed,
    /// The games it brought to the library (a second copy of one that was there too).
    pub games: Vec<Brought>,
}

/// A game a code brought.
#[derive(Clone, Debug, Serialize)]
pub struct Brought {
    /// Its id in the library.
    pub id: i64,
    pub name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RedeemInput {
    /// The code (AAAAA-BBBBB-CCCCC).
    code: String,
    /// The store it's from: `steam`, `epic` or `gog`. Without it, the code's shape tells.
    store: Option<String>,
}

fn stores(all: &[Arc<dyn Store>]) -> Vec<CodeStore> {
    let has = |s: &Arc<dyn Store>| {
        Some(CodeStore {
            store: s.id(),
            name: s.name(),
            redeems: s.redeems()?,
            signed_out: s.signed_out(),
        })
    };
    all.iter().filter_map(has).collect()
}

/// The store a code is for: the one said, or the one its shape tells.
fn store_for<'a>(
    all: &'a [Arc<dyn Store>],
    said: Option<&str>,
    code: &str,
) -> Result<&'a Arc<dyn Store>, ActionError> {
    let ids = || {
        let ids: Vec<_> = stores(all).iter().map(|s| s.store).collect();
        ids.join(", ")
    };
    let Some(id) = said.or_else(|| codes::store_of(code)) else {
        let why = format!("Say which store the code is from: store={}.", ids());
        return Err(ActionError::BadInput(why));
    };
    let found = all.iter().find(|s| s.id() == id && s.redeems().is_some());
    found.ok_or_else(|| ActionError::BadInput(format!("“{id}” isn't one of these: {}.", ids())))
}

fn redeem(cx: &Context, i: RedeemInput) -> Result<Outcome, ActionError> {
    let code = codes::tidy(&i.code)
        .ok_or_else(|| failed("That isn't a code: it has letters, digits and dashes.".into()))?;
    let store = store_for(cx.engine().stores(), i.store.as_deref(), &code)?;
    let mut redeemed = store
        .redeem(&code, &|q| launch::ask(cx, q))
        .map_err(failed)?;
    let mut games = Vec::new();
    if redeemed.page.is_none() {
        // the code is used by now, whatever becomes of the library
        match brought(store) {
            Ok(found) => games = found,
            Err(e) => eprintln!("ludrift: the library wasn't read after a code: {e}"),
        }
        changed(cx, None);
        // it didn't answer, but the game is there
        redeemed.unsure &= games.is_empty();
    }
    Ok(Outcome {
        store: store.id(),
        name: store.name(),
        redeemed,
        games,
    })
}

/// Reads the store again: the games that came.
fn brought(store: &Arc<dyn Store>) -> Result<Vec<Brought>, ActionError> {
    let conn = open()?;
    let reports = queries::refresh(&conn, std::slice::from_ref(store)).map_err(failed)?;
    let came = reports.into_iter().flat_map(|r| r.came);
    came.map(|id| {
        let name = queries::info(&conn, id).map_err(failed)?.summary.name;
        Ok(Brought { id, name })
    })
    .collect()
}

pub(crate) fn register(r: &mut Registrar) {
    r.action(action(
        "codes.stores",
        "Lists the stores whose codes for games can be redeemed: in Ludrift, or on a page of the store's.",
        Safety::Reads,
        |cx, _: NoInput| Ok(stores(cx.engine().stores())),
    ));
    r.action(action(
        "codes.redeem",
        "Redeems a code for a game on your account. Steam's in Ludrift (its Steam starts out of sight, about 20 seconds); for GOG and Epic it gives the address of their page, with the code filled in.",
        Safety::NeverForAi,
        redeem,
    ));
}

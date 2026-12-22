//! The one list of modules built into Ludrift.
//!
//! Every front end (the window, the `ludrift` terminal program, the MCP server) builds its engine
//! here, so they all have exactly the same features.
//!
//! - **Add a module:** add its crate to `Cargo.toml` (as an optional dependency with a feature of
//!   the same name), and one line to [`modules`].
//! - **Remove a module:** delete its line here and its entry in `Cargo.toml`. Nothing else in
//!   Ludrift refers to it, because everything else only uses actions.

use ludrift_core::{BuildError, Engine, Module};

/// Every module this Ludrift is built with, in the order they register.
#[allow(clippy::vec_init_then_push)]
pub fn modules() -> Vec<Box<dyn Module>> {
    // one push per module, each behind its feature, so a module can be left out of the build
    #[allow(unused_mut)]
    let mut list: Vec<Box<dyn Module>> = Vec::new();
    #[cfg(feature = "settings")]
    list.push(Box::new(ludrift_settings::module::SettingsModule));
    #[cfg(feature = "system")]
    list.push(Box::new(ludrift_detect::DetectModule));
    #[cfg(feature = "steam")]
    list.push(Box::new(ludrift_store_steam::SteamModule));
    #[cfg(feature = "epic")]
    list.push(Box::new(ludrift_store_epic::EpicModule));
    #[cfg(feature = "gog")]
    list.push(Box::new(ludrift_store_gog::GogModule));
    #[cfg(feature = "twintail")]
    list.push(Box::new(ludrift_store_twintail::TwintailModule));
    #[cfg(feature = "migrate")]
    list.push(Box::new(ludrift_migrate::MigrateModule));
    #[cfg(feature = "prices")]
    list.push(Box::new(ludrift_prices::PricesModule));
    #[cfg(feature = "clips")]
    list.push(Box::new(ludrift_clips::ClipsModule));
    #[cfg(feature = "downloads")]
    list.push(Box::new(ludrift_downloads::DownloadsModule));
    #[cfg(feature = "shortcuts")]
    list.push(Box::new(ludrift_shortcuts::ShortcutsModule));
    #[cfg(feature = "verdict")]
    list.push(Box::new(ludrift_verdict::VerdictModule));
    #[cfg(feature = "buying")]
    list.push(Box::new(ludrift_buying::BuyingModule));
    #[cfg(feature = "lookup")]
    list.push(Box::new(ludrift_lookup::LookupModule));
    #[cfg(feature = "runtimes")]
    list.push(Box::new(ludrift_runtimes::RuntimesModule));
    #[cfg(feature = "library")]
    list.push(Box::new(ludrift_library::LibraryModule));
    #[cfg(feature = "update")]
    list.push(Box::new(ludrift_update::UpdateModule));
    list
}

/// Builds the engine with every module, with the AI access saved in Ludrift's preferences.
pub fn engine() -> Result<Engine, BuildError> {
    let engine = modules()
        .into_iter()
        .fold(Engine::builder(), |b, m| b.boxed(m))
        .build()?;
    engine.set_ai_access(ludrift_core::prefs::Prefs::load().ai_access);
    Ok(engine)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_module_registers_cleanly() {
        let engine = super::engine().expect("modules register without clashes");
        assert!(engine.action("actions.list").is_some());
    }
}

//! The icons and other assets the window uses: GPUI Kit's default icon set, plus the Lucide icons
//! Ludrift needs beyond it (embedded one by one, so the program doesn't carry all 1800).

use gpui_kit::{AssetSource, SharedString};
use std::borrow::Cow;

gpui_kit::assets::icon_assets!(
    LudriftIcons,
    [
        Library,
        Store,
        ChartColumn,
        Clapperboard,
        Download,
        Gamepad2,
        Funnel,
        LayoutGrid,
        List,
        X,
        Clock,
        HardDrive
    ]
);

/// Ludrift's icons first, then GPUI Kit's defaults.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        match LudriftIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(LudriftIcons.list(path)?);
        Ok(all)
    }
}

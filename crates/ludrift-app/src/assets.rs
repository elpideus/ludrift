//! The icons and other assets the window uses: Ludrift's symbol (from the brand kit), GPUI Kit's
//! default icon set, plus the Lucide icons Ludrift needs beyond it (embedded one by one, so the
//! program doesn't carry all 1800).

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
        HardDrive,
        Bell,
        CircleStop,
        Wrench,
        Gpu,
        Shield,
        ShieldCheck,
        ShieldX,
        ShieldAlert,
        Atom,
        Newspaper,
        Image,
        Maximize2,
        Volume2,
        VolumeX,
        Tag,
        Flame,
        Sparkles,
        TrendingUp,
        Trophy,
        BadgePercent,
        CalendarClock,
        ShoppingCart,
        Trash,
        CircleQuestionMark,
        BadgeCheck,
        Monitor,
        ArchiveRestore,
        CirclePlus,
        CircleMinus,
        FolderInput,
        Link,
        Users,
        KeyRound,
        Rocket,
        Swords,
        Car,
        Puzzle,
        Tent,
        Gift,
        Layers,
        Crosshair,
        AppWindow,
        Palette,
        Bot,
        RefreshCw,
        FolderSync,
        SlidersHorizontal,
        Gauge,
        Zap,
        Film,
        MonitorPlay,
        Laptop,
        ThumbsUp,
        ThumbsDown,
        SquareTerminal,
        Cpu,
        ChartLine,
        ChartArea,
        UsersRound,
        PackagePlus,
    ]
);

/// Ludrift's own symbol (the Pip L die), drawn in whatever colour the view gives it.
pub const SYMBOL: &str = "brand/symbol.svg";
const SYMBOL_SVG: &[u8] =
    include_bytes!("../../../branding/kit/logo/svg/ludrift-symbol-current.svg");

/// Ludrift's symbol and icons first, then GPUI Kit's defaults.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if path == SYMBOL {
            return Ok(Some(Cow::Borrowed(SYMBOL_SVG)));
        }
        match LudriftIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(LudriftIcons.list(path)?);
        if SYMBOL.starts_with(path) {
            all.push(SYMBOL.into());
        }
        Ok(all)
    }
}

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
        ImageOff,
        Undo2,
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
        Archive,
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
        Minimize2,
        FileDown,
        ArrowUpToLine,
        ArrowRightLeft,
        GripVertical,
        ListStart,
        Lightbulb,
        ListPlus,
        MemoryStick,
        Pencil,
        Package,
        CircleArrowUp,
        ChevronsDownUp,
        FunnelX,
        EyeOff,
        RotateCcw,
        Move,
        LogIn,
        LogOut,
        Flag,
        Castle,
        Type,
    ]
);

/// Ludrift's own symbol (the Pip L die), drawn in whatever colour the view gives it.
pub const SYMBOL: &str = "brand/symbol.svg";
const SYMBOL_SVG: &[u8] =
    include_bytes!("../../../branding/kit/logo/svg/ludrift-symbol-current.svg");

/// The makers of graphics cards, beside the settings only their cards have: one colour, the view's.
pub const NVIDIA: &str = "makers/nvidia.svg";
pub const AMD: &str = "makers/amd.svg";
const OWN: [(&str, &[u8]); 3] = [
    (SYMBOL, SYMBOL_SVG),
    (NVIDIA, include_bytes!("../assets/makers/nvidia.svg")),
    (AMD, include_bytes!("../assets/makers/amd.svg")),
];

/// Ludrift's symbol and icons first, then GPUI Kit's defaults.
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui_kit::Result<Option<Cow<'static, [u8]>>> {
        if let Some((_, svg)) = OWN.iter().find(|(p, _)| *p == path) {
            return Ok(Some(Cow::Borrowed(svg)));
        }
        match LudriftIcons.load(path)? {
            Some(bytes) => Ok(Some(bytes)),
            None => gpui_kit::assets::Assets.load(path),
        }
    }

    fn list(&self, path: &str) -> gpui_kit::Result<Vec<SharedString>> {
        let mut all = gpui_kit::assets::Assets.list(path)?;
        all.extend(LudriftIcons.list(path)?);
        all.extend(
            OWN.iter()
                .filter(|(p, _)| p.starts_with(path))
                .map(|(p, _)| SharedString::from(*p)),
        );
        Ok(all)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui_kit::assets::IconName;

    /// The names after each `mark` in a text (`Lucide::Clock` gives `Clock`).
    fn named<'a>(text: &'a str, mark: &'a str) -> impl Iterator<Item = &'a str> {
        text.match_indices(mark).filter_map(move |(at, _)| {
            let before = text[..at].chars().next_back();
            let after = &text[at + mark.len()..];
            let end = after
                .find(|c: char| !c.is_ascii_alphanumeric())
                .unwrap_or(after.len());
            let name = &after[..end];
            (before.is_none_or(|c| !c.is_alphanumeric() && c != ':')
                && name.starts_with(|c: char| c.is_ascii_uppercase())
                && !name.chars().all(|c| c.is_ascii_uppercase()) | (name == "X"))
                .then_some(name)
        })
    }

    #[test]
    fn every_icon_the_window_draws_is_in_the_program() {
        // one that isn't leaves an empty place, with nothing said
        let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut seen = 0;
        for f in std::fs::read_dir(src).unwrap().flatten() {
            let text = std::fs::read_to_string(f.path()).unwrap();
            let mut marks = vec!["gpui_kit::assets::IconName::"];
            for (alias, mark) in [
                ("IconName as Lucide", "Lucide::"),
                ("IconName as I;", "I::"),
            ] {
                if text.contains(&format!("gpui_kit::assets::{alias}")) {
                    marks.push(mark);
                }
            }
            for name in marks.into_iter().flat_map(|m| named(&text, m)) {
                let Some(icon) = IconName::ALL.iter().find(|i| format!("{i:?}") == name) else {
                    continue;
                };
                seen += 1;
                assert!(
                    Assets.load(&icon.path()).unwrap().is_some(),
                    "{}: {name} isn't in LudriftIcons",
                    f.path().display()
                );
            }
        }
        assert!(seen > 50, "{seen}");
        for (path, _) in OWN {
            assert!(Assets.load(path).unwrap().is_some());
        }
    }
}

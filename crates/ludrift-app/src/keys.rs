//! The window by keyboard alone (SPEC.md section 7, "full keyboard control"):
//!
//! - Tab and Shift+Tab go from control to control; Enter or Space presses the one in focus.
//! - In the games (Tab reaches them, a click on one too): the arrows, Home and End choose a game,
//!   Enter goes to its Play button.
//! - Escape closes what's on top: the palette, a dialog, a question to confirm, a panel.
//! - Ctrl+F the search; Ctrl+1, 2, 3 the Library, Store and Clips pages; Ctrl+, Settings; Ctrl+J
//!   Downloads; Ctrl+K the palette; F5 reads the library again.

use gpui_kit::KeyBinding;

gpui_kit::actions!(
    ludrift,
    [
        NextFocus,
        PreviousFocus,
        FindGame,
        ShowLibrary,
        ShowStore,
        ShowClips,
        ShowSettings,
        ShowDownloads,
        CloseTop,
        Reload,
        Up,
        Down,
        Left,
        Right,
        First,
        Last,
        ToPlay,
    ]
);

/// The keys of the whole window.
pub const SHELL: &str = "Shell";
/// The keys of the games, when they have the focus.
pub const GAMES: &str = "Games";

/// Sets the keys up. Call once, at startup.
pub fn bind(cx: &mut gpui_kit::App) {
    let shell = Some(SHELL);
    let games = Some(GAMES);
    cx.bind_keys([
        KeyBinding::new("tab", NextFocus, shell),
        KeyBinding::new("shift-tab", PreviousFocus, shell),
        KeyBinding::new("ctrl-f", FindGame, shell),
        KeyBinding::new("ctrl-1", ShowLibrary, shell),
        KeyBinding::new("ctrl-2", ShowStore, shell),
        KeyBinding::new("ctrl-3", ShowClips, shell),
        KeyBinding::new("ctrl-,", ShowSettings, shell),
        KeyBinding::new("ctrl-j", ShowDownloads, shell),
        KeyBinding::new("escape", CloseTop, shell),
        KeyBinding::new("f5", Reload, shell),
        KeyBinding::new("up", Up, games),
        KeyBinding::new("down", Down, games),
        KeyBinding::new("left", Left, games),
        KeyBinding::new("right", Right, games),
        KeyBinding::new("home", First, games),
        KeyBinding::new("end", Last, games),
        KeyBinding::new("enter", ToPlay, games),
    ]);
}

/// Where a move by the arrows lands, in a list of `count` games shown `per_row` to a row: the index
/// to select, from `at` (none selected: the first). `None`: there's nowhere to go.
pub fn step(at: Option<usize>, count: usize, per_row: usize, key: Move) -> Option<usize> {
    if count == 0 {
        return None;
    }
    let Some(at) = at.filter(|a| *a < count) else {
        return Some(0);
    };
    let per_row = per_row.max(1);
    let to = match key {
        Move::Up => at.checked_sub(per_row)?,
        Move::Down => (at + per_row).min(count - 1),
        Move::Left => at.checked_sub(1)?,
        Move::Right => (at + 1).min(count - 1),
        Move::First => 0,
        Move::Last => count - 1,
    };
    Some(to)
}

/// A move among the games.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Up,
    Down,
    Left,
    Right,
    First,
    Last,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_arrows_move_through_rows_of_covers() {
        // 10 games, 4 to a row: 0 1 2 3 / 4 5 6 7 / 8 9
        assert_eq!(step(None, 10, 4, Move::Down), Some(0));
        assert_eq!(step(Some(1), 10, 4, Move::Down), Some(5));
        assert_eq!(
            step(Some(6), 10, 4, Move::Down),
            Some(9),
            "the last row is short"
        );
        assert_eq!(step(Some(2), 10, 4, Move::Up), None, "the first row stays");
        assert_eq!(step(Some(4), 10, 4, Move::Left), Some(3));
        assert_eq!(step(Some(0), 10, 4, Move::Left), None);
        assert_eq!(step(Some(9), 10, 4, Move::Right), Some(9));
        assert_eq!(step(Some(5), 10, 4, Move::Last), Some(9));
        assert_eq!(step(Some(5), 10, 4, Move::First), Some(0));
        // a list is one game to a row
        assert_eq!(step(Some(5), 10, 1, Move::Down), Some(6));
        assert_eq!(step(Some(5), 0, 1, Move::Down), None);
        // a selected game that's filtered out: from the first
        assert_eq!(step(Some(40), 10, 4, Move::Down), Some(0));
    }
}

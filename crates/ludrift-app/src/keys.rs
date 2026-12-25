//! The window by keyboard alone (SPEC.md section 7, "full keyboard control"):
//!
//! - Tab and Shift+Tab go from control to control; Enter or Space presses the one in focus.
//! - In the games (Tab reaches them, a click on one too): the arrows, Home and End choose a game,
//!   Enter goes to its Play button.
//! - Escape closes what's on top: the palette, a dialog, a question to confirm, a panel.
//! - Ctrl+F the search (the Store's own when it's shown); Ctrl+1, 2, 3 the Library, Store and Clips pages; Ctrl+, Settings; Ctrl+J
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

/// Where a move by the arrows lands among rows of games: `rows` are their lengths (rows can be
/// short: a group's last row, a folded group's none). Gives the (row, column) to select, from `at`
/// (none selected, or gone: the first game). `None`: there's nowhere to go.
pub fn step(rows: &[usize], at: Option<(usize, usize)>, key: Move) -> Option<(usize, usize)> {
    let filled = |r: &usize| rows[*r] > 0;
    let first = (0..rows.len()).find(filled)?;
    let last = (0..rows.len()).rev().find(filled)?;
    let Some((r, c)) = at.filter(|(r, c)| *r < rows.len() && *c < rows[*r]) else {
        return Some((first, 0));
    };
    let column = |r2: usize| (r2, c.min(rows[r2] - 1));
    Some(match key {
        Move::Up => column((0..r).rev().find(filled)?),
        // the last row: to its last game
        Move::Down => match (r + 1..rows.len()).find(filled) {
            Some(r2) => column(r2),
            None => (r, rows[r] - 1),
        },
        Move::Left if c > 0 => (r, c - 1),
        Move::Left => {
            let r2 = (0..r).rev().find(filled)?;
            (r2, rows[r2] - 1)
        }
        Move::Right if c + 1 < rows[r] => (r, c + 1),
        Move::Right => match (r + 1..rows.len()).find(filled) {
            Some(r2) => (r2, 0),
            None => (r, c),
        },
        Move::First => (first, 0),
        Move::Last => (last, rows[last] - 1),
    })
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
        let rows = [4, 4, 2];
        assert_eq!(step(&rows, None, Move::Down), Some((0, 0)));
        assert_eq!(step(&rows, Some((0, 1)), Move::Down), Some((1, 1)));
        assert_eq!(
            step(&rows, Some((1, 2)), Move::Down),
            Some((2, 1)),
            "the last row is short"
        );
        assert_eq!(
            step(&rows, Some((0, 2)), Move::Up),
            None,
            "the first row stays"
        );
        assert_eq!(step(&rows, Some((1, 0)), Move::Left), Some((0, 3)));
        assert_eq!(step(&rows, Some((0, 0)), Move::Left), None);
        assert_eq!(step(&rows, Some((2, 1)), Move::Right), Some((2, 1)));
        assert_eq!(step(&rows, Some((0, 3)), Move::Right), Some((1, 0)));
        assert_eq!(step(&rows, Some((1, 1)), Move::Last), Some((2, 1)));
        assert_eq!(step(&rows, Some((1, 1)), Move::First), Some((0, 0)));
        // a list is one game to a row
        assert_eq!(step(&[1, 1, 1], Some((1, 0)), Move::Down), Some((2, 0)));
        assert_eq!(step(&[], Some((1, 0)), Move::Down), None);
        // a selected game that's filtered out: from the first
        assert_eq!(step(&rows, Some((40, 0)), Move::Down), Some((0, 0)));
        // groups: a heading row has no games, a folded group none either
        let grouped = [0, 3, 0, 0, 0, 2];
        assert_eq!(step(&grouped, None, Move::Right), Some((1, 0)));
        assert_eq!(step(&grouped, Some((1, 2)), Move::Down), Some((5, 1)));
        assert_eq!(step(&grouped, Some((5, 0)), Move::Up), Some((1, 0)));
        assert_eq!(step(&grouped, Some((5, 0)), Move::Left), Some((1, 2)));
        assert_eq!(step(&grouped, Some((1, 0)), Move::Up), None);
    }
}

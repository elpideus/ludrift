//! Times as the clock here shows them: `2026-12-23 21:10`, as people read and type them. Everything
//! is kept in Unix seconds; only what's shown and typed goes through here.

use std::fmt;

/// A time in this computer's time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Local {
    pub year: i32,
    /// 1 to 12.
    pub month: i32,
    pub day: i32,
    pub hour: i32,
    pub minute: i32,
}

/// A Unix time, here.
pub fn of(secs: i64) -> Local {
    let t = secs as libc::time_t;
    // SAFETY: localtime_r only fills the struct it's given; it stays zeroed for a time it can't hold
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        libc::localtime_r(&t, &mut tm);
        tm
    };
    Local {
        year: tm.tm_year + 1900,
        month: tm.tm_mon + 1,
        day: tm.tm_mday,
        hour: tm.tm_hour,
        minute: tm.tm_min,
    }
}

/// The Unix time of a time typed as [`Local`] shows it. A day alone is its midnight. None: it isn't
/// one, or there is no such day.
pub fn parse(text: &str) -> Option<i64> {
    let mut parts = text.split_whitespace();
    let (day, time) = (parts.next()?, parts.next().unwrap_or("00:00"));
    if parts.next().is_some() {
        return None;
    }
    let [year, month, day] = numbers(day, '-')?;
    let [hour, minute] = numbers(time, ':')?;
    let known = (1970..=9999).contains(&year)
        && (1..=12).contains(&month)
        && (1..=31).contains(&day)
        && (0..=23).contains(&hour)
        && (0..=59).contains(&minute);
    if !known {
        return None;
    }
    // SAFETY: mktime only reads and tidies the struct it's given
    let secs = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        tm.tm_year = year - 1900;
        tm.tm_mon = month - 1;
        tm.tm_mday = day;
        tm.tm_hour = hour;
        tm.tm_min = minute;
        // the time zone's own rules say whether it's summer time
        tm.tm_isdst = -1;
        libc::mktime(&mut tm) as i64
    };
    // 31 June would be 1 July: not what was typed
    let there = of(secs);
    (secs >= 0 && (there.month, there.day) == (month, day)).then_some(secs)
}

/// `N` numbers with `by` between them.
fn numbers<const N: usize>(text: &str, by: char) -> Option<[i32; N]> {
    let all: Option<Vec<i32>> = text
        .split(by)
        .map(|n| {
            let digits = !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
            digits.then(|| n.parse().ok()).flatten()
        })
        .collect();
    all?.try_into().ok()
}

impl fmt::Display for Local {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(
            f,
            "{:04}-{:02}-{:02} {:02}:{:02}",
            self.year, self.month, self.day, self.hour, self.minute
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_typed_is_the_time_shown() {
        for text in ["2026-12-23 21:10", "1999-01-01 00:00", "2024-02-29 12:59"] {
            assert_eq!(of(parse(text).unwrap()).to_string(), text);
        }
        assert_eq!(parse("2026-12-23"), parse("2026-12-23 00:00"));
        assert_eq!(parse("  2026-1-3   9:05 "), parse("2026-01-03 09:05"));
    }

    #[test]
    fn what_is_no_time_is_told() {
        for text in [
            "",
            "yesterday",
            "2026-13-01",
            "2026-02-30 10:00",
            "2025-02-29",
            "2026-12-23 24:00",
            "2026-12-23 21",
            "2026-12-23 21:10 x",
            "2026-12",
            "0026-12-23",
            "2026-+2-03",
            "23-12-2026",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }
}

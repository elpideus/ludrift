//! Dates as Steam's pages write them ("10 Dec, 2026").

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn written(day: u32, month: usize, year: u32) -> Option<String> {
    let name = MONTHS.get(month.checked_sub(1)?)?;
    ((1..=31).contains(&day) && year > 1950).then(|| format!("{day} {name}, {year}"))
}

/// From `2026-12-10T08:00:00Z`.
pub fn from_iso(text: &str) -> Option<String> {
    let mut parts = text.get(..10)?.split('-');
    let year = parts.next()?.parse().ok()?;
    let month = parts.next()?.parse().ok()?;
    written(parts.next()?.parse().ok()?, month, year)
}

/// From `December 14, 2026`. One without a day ("2027", "Q2 2027") stays as it is; words without a
/// year ("TBA") give nothing.
pub fn from_words(text: &str) -> Option<String> {
    let text = text.trim();
    let parts: Vec<&str> = text.split([' ', ',']).filter(|p| !p.is_empty()).collect();
    if let [month, day, year] = parts[..]
        && let Some(m) = MONTHS.iter().position(|m| month.starts_with(m))
        && let (Ok(day), Ok(year)) = (day.parse(), year.parse())
    {
        return written(day, m + 1, year);
    }
    let has_year = parts
        .iter()
        .any(|p| p.len() == 4 && p.chars().all(|c| c.is_ascii_digit()));
    has_year.then(|| text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_read_as_on_steam() {
        assert_eq!(
            from_iso("2026-12-10T08:00:00Z").as_deref(),
            Some("10 Dec, 2026")
        );
        assert_eq!(from_iso("2026-13-10"), None);
        assert_eq!(from_iso("soon"), None);
        assert_eq!(
            from_words(" December 14, 2026").as_deref(),
            Some("14 Dec, 2026")
        );
        assert_eq!(from_words("Q2 2027").as_deref(), Some("Q2 2027"));
        assert_eq!(from_words("TBA"), None);
    }
}

//! What a game's requirements ask for, read from the store's free text ("Memory: 8 GB RAM",
//! "Graphics: GTX 970 4GB / RX 480", "Storage: 70 GB available space"). An estimate: stores write
//! these however they like.

use crate::gpus;
use serde::Serialize;

/// One level of requirements (minimum or recommended).
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Needs {
    pub memory_gib: Option<f64>,
    /// The card asked for (the most modest alternative), as the table names it.
    pub gpu: Option<String>,
    #[serde(skip)]
    pub gpu_score: Option<u32>,
    pub vram_gib: Option<f64>,
    pub storage_gib: Option<f64>,
}

impl Needs {
    pub fn is_empty(&self) -> bool {
        self.memory_gib.is_none()
            && self.gpu.is_none()
            && self.vram_gib.is_none()
            && self.storage_gib.is_none()
    }
}

/// Reads a requirements text.
pub fn parse(text: &str) -> Needs {
    let mut n = Needs::default();
    for line in text
        .split(['\n', '•'])
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        let Some((label, value)) = line.split_once(':') else {
            continue;
        };
        let label = label.trim().to_lowercase();
        if label.contains("memory") && !label.contains("video") || label == "ram" {
            n.memory_gib = sizes(value).into_iter().reduce(f64::min);
        } else if label.contains("graphics") || label.contains("video") || label == "gpu" {
            if let Some(card) = gpus::needed(value) {
                n.gpu = Some(card.name.to_string());
                n.gpu_score = Some(card.score);
            }
            // "4 GB" next to a card is its video memory; a plain "2 GB" line too
            n.vram_gib = sizes(value).into_iter().reduce(f64::min);
        } else if label.contains("storage")
            || label.contains("hard drive")
            || label.contains("hard disk")
            || label.contains("disk space")
        {
            n.storage_gib = sizes(value).into_iter().reduce(f64::max);
        }
    }
    n
}

/// Every size in a text, in GiB: "8 GB", "512MB", "1.5 GB", "1 TB".
fn sizes(text: &str) -> Vec<f64> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if !chars[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '.' || chars[i] == ',') {
            i += 1;
        }
        let number: String = chars[start..i]
            .iter()
            .map(|c| if *c == ',' { '.' } else { *c })
            .collect();
        let mut j = i;
        while j < chars.len() && chars[j] == ' ' {
            j += 1;
        }
        let unit: String = chars[j..]
            .iter()
            .take_while(|c| c.is_ascii_alphabetic())
            .collect::<String>()
            .to_lowercase();
        let Ok(value) = number.trim_end_matches('.').parse::<f64>() else {
            continue;
        };
        let gib = match unit.as_str() {
            "gb" | "gib" | "g" => value,
            "mb" | "mib" => value / 1024.0,
            "tb" | "tib" => value * 1024.0,
            _ => continue,
        };
        out.push(gib);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steam_requirements_read() {
        let n = parse(
            "• OS: Windows 10 64-bit\n• Processor: Intel Core i5-4460\n• Memory: 8 GB RAM\n• Graphics: NVIDIA GeForce GTX 970, 4 GB / AMD Radeon RX 480\n• DirectX: Version 11\n• Storage: 70 GB available space",
        );
        assert_eq!(n.memory_gib, Some(8.0));
        assert_eq!(n.gpu.as_deref(), Some("gtx 970"));
        assert_eq!(n.vram_gib, Some(4.0));
        assert_eq!(n.storage_gib, Some(70.0));
    }

    #[test]
    fn units_and_odd_labels() {
        let n =
            parse("Memory: 512 MB RAM\nVideo Card: DirectX 9 card with 128MB\nHard Drive: 1,5 GB");
        assert_eq!(n.memory_gib, Some(0.5));
        assert_eq!(n.gpu, None);
        assert_eq!(n.vram_gib, Some(0.125));
        assert_eq!(n.storage_gib, Some(1.5));
        assert!(parse("OS: Windows XP").is_empty());
    }
}

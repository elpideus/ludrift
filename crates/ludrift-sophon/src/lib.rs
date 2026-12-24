//! HoYoverse's downloads, which it calls "Sophon": Genshin Impact, Honkai: Star Rail, Zenless Zone
//! Zero, Honkai Impact 3rd, Petit Planet.
//!
//! A version of a game is one or more lists of files ([`lists`]); a file is a row of pieces of up to
//! 4 MB, each a download of its own with its checksum. For an update there can also be patches from
//! the last versions ([`hdiff`]), which are smaller than the pieces that changed.
//!
//! [`work`] brings a folder to a version: it repairs, updates and installs. It knows nothing of
//! stores: what to bring where is the caller's.
//!
//! The formats were learned from `fischl` (TwintailTeam, GPL-3.0) and `hdiffpatch-rs` (TwintailTeam,
//! MIT), and checked against HoYoverse's servers.

#[cfg(any(test, feature = "fake"))]
pub mod fake;
pub mod hdiff;
pub mod lists;
pub mod web;
mod wire;
pub mod work;

pub use lists::Part;
pub use work::{Had, Work};

use md5::{Digest, Md5};

/// An MD5 sum: what HoYoverse checks its files by.
pub type Sum = [u8; 16];

pub(crate) fn sum(bytes: &[u8]) -> Sum {
    Md5::digest(bytes).into()
}

/// A sum as HoYoverse writes it: 32 hexadecimal digits.
pub(crate) fn sum_from(text: &str) -> Option<Sum> {
    let text = text.trim().as_bytes();
    let mut out = [0; 16];
    if text.len() != 32 {
        return None;
    }
    for (o, two) in out.iter_mut().zip(text.chunks(2)) {
        *o = u8::from_str_radix(std::str::from_utf8(two).ok()?, 16).ok()?;
    }
    Some(out)
}

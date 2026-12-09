//! Reading a file that isn't UTF-8 (#556): a Latin-1 or UTF-16 script is decoded to text; a
//! binary (git's test: a NUL in its first 8000 bytes) is only searched for the environment files.

use crate::inputs::paths::ENV_FILES;
use regex::bytes::Regex;
use std::sync::LazyLock;

/// The text of a file's `bytes`, to search and follow names in: UTF-8, UTF-16 (with a byte
/// order mark, or a NUL at every other byte of its start), or else Latin-1. `None` for a binary:
/// a NUL in the first 8000 bytes (git's test) that isn't UTF-16 text.
pub(super) fn decoded(bytes: &[u8]) -> Option<String> {
    let units = |bytes: &[u8], big: bool| -> String {
        let units: Vec<u16> = (bytes.as_chunks::<2>().0.iter())
            .map(|pair| {
                if big {
                    u16::from_be_bytes(*pair)
                } else {
                    u16::from_le_bytes(*pair)
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xff, 0xfe, rest @ ..] => return Some(units(rest, false)),
        [0xfe, 0xff, rest @ ..] => return Some(units(rest, true)),
        _ => {}
    }
    let start = &bytes[..bytes.len().min(8000)];
    if !start.contains(&0) {
        return Some(String::from_utf8_lossy(bytes).into_owned());
    }
    // ASCII as UTF-16: a NUL at every odd byte (little-endian) or every even one (big-endian).
    let nul_at = |parity: usize| {
        (start.iter().enumerate()).all(|(at, byte)| (*byte == 0) == (at % 2 == parity))
    };
    match (nul_at(1), nul_at(0)) {
        (true, _) => Some(units(bytes, false)),
        (_, true) => Some(units(bytes, true)),
        _ => None,
    }
}

/// Whether a binary's `bytes` hold one of the names, or a workflow command, as ASCII or as
/// UTF-16 of either byte order at any offset. Only these are searched: names it holds aren't
/// followed (a 4 MB archive holds many words).
pub(super) fn binary_writes(bytes: &[u8]) -> bool {
    static SEARCHES: LazyLock<[Regex; 2]> = LazyLock::new(|| {
        // Each word as ASCII, and with a NUL between its letters: UTF-16 of either byte order.
        let either = |words: &[&str]| -> String {
            (words.iter())
                .flat_map(|word| {
                    let wide: Vec<String> = word
                        .chars()
                        .map(|c| regex::escape(&c.to_string()))
                        .collect();
                    [regex::escape(word), wide.join(r"\x00")]
                })
                .collect::<Vec<_>>()
                .join("|")
        };
        let built = |pattern: String| Regex::new(&pattern).expect("a literal pattern");
        [
            built(format!("(?-u){}", either(ENV_FILES))),
            built(format!("(?i-u){}", either(&["::add-path::", "::set-env "]))),
        ]
    });
    SEARCHES.iter().any(|search| search.is_match(bytes))
}

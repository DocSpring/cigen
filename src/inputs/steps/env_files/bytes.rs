//! Reading a file that isn't UTF-8 (#556): every file is read as text several ways, since a
//! shell runs straight past a NUL and a binary may hold UTF-16 at any offset: its bytes as
//! UTF-8 or Latin-1, and, when it holds a NUL, as UTF-16 of each byte order at each alignment.
//! For characters below U+0100 one byte order at one alignment reads as the other at the other;
//! beyond them (a CJK name) each reads differently.

/// Each text a file's `bytes` may be read as: UTF-8 (or Latin-1, byte for byte, when it isn't
/// UTF-8), and when they hold a NUL, UTF-16 little- and big-endian from the first byte and from
/// the second. A word in any of them may name a file to follow, so a NUL in a script, UTF-16
/// after binary bytes and UTF-16 with characters beyond ASCII are all read.
pub(super) fn views(bytes: &[u8]) -> Vec<String> {
    let first = match std::str::from_utf8(bytes) {
        Ok(text) => text.to_string(),
        Err(_) => bytes.iter().map(|byte| char::from(*byte)).collect(),
    };
    let mut views = vec![first];
    if bytes.contains(&0) {
        for offset in [0, 1] {
            let pairs = bytes.get(offset..).unwrap_or_default().as_chunks::<2>().0;
            for big in [false, true] {
                let units: Vec<u16> = (pairs.iter())
                    .map(|pair| {
                        if big {
                            u16::from_be_bytes(*pair)
                        } else {
                            u16::from_le_bytes(*pair)
                        }
                    })
                    .collect();
                views.push(String::from_utf16_lossy(&units));
            }
        }
    }
    views
}

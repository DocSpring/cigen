//! Version strings in image tags and pins.

/// `version` is `X.Y.Z`, all digits: a tag that names one release.
pub fn is_exact(version: &str) -> bool {
    let parts: Vec<&str> = version.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.chars().all(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_three_numbers_are_exact() {
        assert!(is_exact("22.11.0"));
        for loose in ["22", "22.11", "22.11.x", "3.4.1-slim", "", "22..1"] {
            assert!(!is_exact(loose), "{loose}");
        }
    }
}

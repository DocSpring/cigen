//! Every dated Rust manifest, from `manifests.txt` on the dist server, so a floating channel can
//! be resolved as of a past date (replay). Each line is
//! `static.rust-lang.org/dist/<YYYY-MM-DD>/channel-rust-<channel>.toml`, and a channel's
//! manifest is republished on each of its releases, point releases included.

use std::collections::{BTreeMap, BTreeSet};

/// The dates each channel published a manifest.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct ManifestIndex {
    dates: BTreeMap<String, BTreeSet<String>>,
}

impl ManifestIndex {
    pub fn parse(text: &str) -> Self {
        let mut dates: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for line in text.lines() {
            let Some((date, file)) = line
                .trim()
                .rsplit_once("/dist/")
                .and_then(|(_, rest)| rest.split_once('/'))
            else {
                continue;
            };
            let Some(channel) = file
                .strip_prefix("channel-rust-")
                .and_then(|name| name.strip_suffix(".toml"))
            else {
                continue;
            };
            dates
                .entry(channel.to_string())
                .or_default()
                .insert(date.to_string());
        }
        Self { dates }
    }

    /// The date of `channel`'s latest manifest on or before `date` (`YYYY-MM-DD`), or `None`
    /// if it had published none by then.
    pub fn as_of(&self, channel: &str, date: &str) -> Option<&str> {
        self.dates
            .get(channel)?
            .range(..=date.to_string())
            .next_back()
            .map(String::as_str)
    }
}

/// The UTC date (`YYYY-MM-DD`) of a Unix time.
pub fn utc_date(unix_time: i64) -> String {
    // Howard Hinnant's days-to-civil algorithm.
    let days = unix_time.div_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::{ManifestIndex, utc_date};

    const TEXT: &str = "static.rust-lang.org/dist/2026-10-16/channel-rust-stable.toml
static.rust-lang.org/dist/2026-11-27/channel-rust-stable.toml
static.rust-lang.org/dist/2026-11-27/channel-rust-1.100.toml
static.rust-lang.org/dist/2026-12-03/channel-rust-nightly.toml
static.rust-lang.org/dist/2026-12-04/channel-rust-nightly.toml
";

    #[test]
    fn a_channel_resolves_to_its_latest_manifest_by_then() {
        let index = ManifestIndex::parse(TEXT);
        assert_eq!(index.as_of("stable", "2026-11-26"), Some("2026-10-16"));
        assert_eq!(index.as_of("stable", "2026-11-27"), Some("2026-11-27"));
        assert_eq!(index.as_of("nightly", "2026-12-31"), Some("2026-12-04"));
        assert_eq!(index.as_of("1.100", "2026-12-01"), Some("2026-11-27"));
        assert_eq!(index.as_of("stable", "2026-01-01"), None);
        assert_eq!(index.as_of("beta", "2026-12-01"), None);
    }

    #[test]
    fn unix_times_become_utc_dates() {
        assert_eq!(utc_date(0), "1970-01-01");
        assert_eq!(utc_date(1_767_225_600), "2026-01-01");
        assert_eq!(utc_date(1_767_225_599), "2025-12-31");
        assert_eq!(utc_date(951_782_400), "2000-02-29");
    }
}

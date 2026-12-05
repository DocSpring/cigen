//! Floating Rust channels: resolved to the channel's current manifest checksum, or, in replay,
//! to the date of its latest manifest on or before the commit's.

use super::index::ManifestIndex;
use super::{INDEX_TIMEOUT, Resolution, TIMEOUT, fetch, unresolved};
use anyhow::{Result, bail};
use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};

/// Where the dist server is: `CIGEN_RUST_DIST_URL` (a `file://` directory in tests), else
/// `https://static.rust-lang.org`. Channel checksums are under `dist/`.
const DIST_URL_VAR: &str = "CIGEN_RUST_DIST_URL";
const DIST_URL: &str = "https://static.rust-lang.org";

pub(super) fn name(channel: &str) -> String {
    format!("the rust `{channel}` channel")
}

/// What `channel` resolves to as of `date`, from the replay's index.
pub(super) fn as_of(channel: &str, date: &str, index: &ManifestIndex) -> Resolution {
    let name = name(channel);
    match index.as_of(channel, date) {
        Some(published) => Resolution {
            value: format!("manifest of {published}"),
            described: format!("{name} as of {date} (its manifest of {published})"),
            release: None,
        },
        None => Resolution {
            value: "no manifest".to_string(),
            described: format!("{name}, which had no release by {date}"),
            release: None,
        },
    }
}

/// The channel's current checksum, fetched once per process.
pub(super) fn live(channel: &str) -> Resolution {
    static CACHE: OnceLock<Mutex<BTreeMap<String, Resolution>>> = OnceLock::new();
    let cache = CACHE.get_or_init(Default::default);
    let mut cache = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let name = name(channel);
    cache
        .entry(channel.to_string())
        .or_insert_with(|| match fetch_checksum(channel) {
            Ok(checksum) => Resolution {
                described: format!("{name}'s current manifest (sha256 {})", &checksum[..12]),
                value: checksum,
                release: None,
            },
            Err(error) => {
                let resolution = unresolved(&name, &format!("{error:#}"));
                crate::report::warn(
                    "unresolved_version",
                    resolution.described.clone(),
                    format!("warning: {}", resolution.described),
                );
                resolution
            }
        })
        .clone()
}

fn fetch_checksum(channel: &str) -> Result<String> {
    let body = fetch(
        DIST_URL_VAR,
        DIST_URL,
        &format!("dist/channel-rust-{channel}.toml.sha256"),
        TIMEOUT,
    )?;
    let checksum = body.split_whitespace().next().unwrap_or_default();
    if checksum.len() != 64 || !checksum.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("the checksum file for channel `{channel}` doesn't hold a sha256");
    }
    Ok(checksum.to_ascii_lowercase())
}

pub(super) fn fetch_index() -> Result<ManifestIndex> {
    let text = fetch(DIST_URL_VAR, DIST_URL, "manifests.txt", INDEX_TIMEOUT)?;
    Ok(ManifestIndex::parse(&text))
}

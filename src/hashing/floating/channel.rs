//! Which Rust toolchain names float. rustup reads `<channel>[-<date>][-<host>]`, where the
//! channel is `stable`, `beta`, `nightly` or a version. A full version (`1.80.1`) or a dated
//! channel (`nightly-2026-12-01`) names one toolchain; a bare channel or a version without its
//! patch (`1.80`, the latest 1.80.x) names whatever its latest release is.

use anyhow::{Context, Result};
use std::path::Path;

/// The channel to resolve if `spec` floats, or `None` if it names one toolchain (or a custom
/// toolchain rustup links by name, which cigen can't resolve and leaves as written).
pub fn floating(spec: &str) -> Option<String> {
    let spec = spec.trim();
    let mut parts = spec.split('-');
    let channel = parts.next()?;
    let rest: Vec<&str> = parts.collect();
    // A date right after the channel pins it: `nightly-2026-12-01`, `stable-2026-11-27`.
    if rest.first().is_some_and(|part| is_year(part)) {
        return None;
    }
    let floats = match channel {
        "stable" | "beta" | "nightly" => true,
        version => {
            let numbers: Vec<&str> = version.split('.').collect();
            numbers.len() == 2 && numbers.iter().all(|n| is_number(n))
        }
    };
    floats.then(|| channel.to_string())
}

/// The host a floating toolchain names after its channel (`aarch64-apple-darwin` in
/// `stable-aarch64-apple-darwin`), if any.
pub fn host(spec: &str) -> Option<String> {
    floating(spec)?;
    let (_, host) = spec.trim().split_once('-')?;
    (!host.is_empty()).then(|| host.to_string())
}

/// The channel a toolchain file names: the `channel` of `rust-toolchain.toml`'s `[toolchain]`
/// table, or a legacy `rust-toolchain` file's single line. `None` when it names no channel
/// (only `path`, a custom toolchain).
pub fn from_file(path: &Path) -> Result<Option<String>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("reading the toolchain file {}", path.display()))?;
    from_text(&text, path)
}

/// [`from_file`] for a toolchain file's `text`, already read (the rust module reads it through
/// `crate::tree`); `path` names it in errors.
pub fn from_text(text: &str, path: &Path) -> Result<Option<String>> {
    let trimmed = text.trim();
    if !trimmed.contains('[') && !trimmed.contains('=') {
        // The legacy format: just the toolchain's name.
        return Ok((!trimmed.is_empty()).then(|| trimmed.to_string()));
    }
    let table: toml::Table = trimmed
        .parse()
        .with_context(|| format!("parsing the toolchain file {}", path.display()))?;
    Ok(table
        .get("toolchain")
        .and_then(|toolchain| toolchain.get("channel"))
        .and_then(|channel| channel.as_str())
        .map(str::to_string))
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

fn is_year(text: &str) -> bool {
    text.len() == 4 && is_number(text)
}

#[cfg(test)]
mod tests {
    use super::{floating, host};

    #[test]
    fn a_floating_toolchain_keeps_its_host() {
        assert_eq!(
            host("stable-aarch64-apple-darwin").as_deref(),
            Some("aarch64-apple-darwin")
        );
        assert_eq!(
            host("1.80-x86_64-unknown-linux-gnu").as_deref(),
            Some("x86_64-unknown-linux-gnu")
        );
        assert_eq!(host("stable"), None);
        assert_eq!(
            host("nightly-2026-12-01-aarch64-apple-darwin"),
            None,
            "dated: doesn't float"
        );
    }

    #[test]
    fn channels_and_minor_versions_float() {
        for (spec, channel) in [
            ("stable", "stable"),
            ("beta", "beta"),
            ("nightly", "nightly"),
            ("1.80", "1.80"),
            ("stable-x86_64-unknown-linux-gnu", "stable"),
            ("1.80-aarch64-apple-darwin", "1.80"),
        ] {
            assert_eq!(floating(spec).as_deref(), Some(channel), "{spec}");
        }
    }

    #[test]
    fn full_versions_and_dated_channels_are_exact() {
        for spec in [
            "1.80.1",
            "nightly-2026-12-01",
            "stable-2026-11-27",
            "nightly-2026-12-01-x86_64-unknown-linux-gnu",
            "my-custom-toolchain",
        ] {
            assert_eq!(floating(spec), None, "{spec}");
        }
    }
}

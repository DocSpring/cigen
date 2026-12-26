//! The `rust` module's `toolchain: msrv`: the `rust-version` a `Cargo.toml` names, read when the
//! job is hashed. It resolves to itself, and the hash step hands it to the install step, so a
//! bump to `rust-version` reruns the job and installs the new version without a regenerate.

use super::{FloatingPin, Resolution, release_output};

/// The `toolchain` of a `rust-version` pin. Its channel is the version (`1.75`).
pub const RUST_MSRV: &str = "rust_msrv";

impl FloatingPin {
    /// The `rust-version` of the `rust` module in `path`, already checked as a version.
    pub fn rust_msrv(version: String, path: &str) -> Self {
        Self {
            toolchain: RUST_MSRV.to_string(),
            channel: version,
            output: Some(rust_msrv_output(path)),
            host: None,
            given: None,
            login: None,
        }
    }
}

/// The hash step's output that holds the `rust-version` of the `rust` module in `path`.
pub fn rust_msrv_output(path: &str) -> String {
    release_output("rust_msrv", path)
}

pub(super) fn resolve(version: &str) -> Resolution {
    Resolution {
        value: version.to_string(),
        described: format!("`rust-version` {version}"),
        release: Some(version.to_string()),
    }
}

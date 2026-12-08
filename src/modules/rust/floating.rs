//! The rust module's floating pins: a channel that names a moving target, from `toolchain:` or
//! the toolchain file, resolved when hashing (`crate::hashing::floating`).

use super::Toolchain;
use crate::hashing::floating::{FloatingPin, rust_channel_from_text};
use anyhow::Result;
use std::path::Path;

/// The channel to resolve, if the toolchain floats. The file is read at the commit being
/// hashed, since its `channel` can change without the module's parameters changing.
pub(super) fn pins(toolchain: &Toolchain, root: &Path) -> Result<Vec<FloatingPin>> {
    let spec = match toolchain {
        Toolchain::Channel(channel) => Some(channel.clone()),
        Toolchain::File(file) => {
            let path = Path::new(file);
            rust_channel_from_text(&crate::tree::read_file(root, path)?, path)?
        }
    };
    Ok(spec
        .as_deref()
        .and_then(FloatingPin::rust)
        .into_iter()
        .collect())
}

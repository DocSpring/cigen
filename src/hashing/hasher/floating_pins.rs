//! What each of a job's floating pins (a toolchain channel, an image tag, an action by tag)
//! resolves to now, mixed into its hash: a new release changes it.

use super::JobHasher;
use crate::hashing::floating::FloatingPin;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// What the pins resolved to, for the job's explanation and the generated steps.
pub(super) struct Resolved {
    pub node_releases: BTreeMap<String, String>,
    pub release_outputs: BTreeMap<String, String>,
    pub own_rust_channels: BTreeMap<String, String>,
}

impl JobHasher<'_, '_> {
    /// Mixes each pin's resolution into `hasher`, in order, and notes the image and action tags
    /// for every job hashed so far.
    pub(super) fn mix_floating(
        &mut self,
        pins: &[FloatingPin],
        hasher: &mut Sha256,
        also_hashed: &mut Vec<String>,
    ) -> Resolved {
        let mut node_releases = BTreeMap::new();
        let mut release_outputs = BTreeMap::new();
        let mut own_rust_channels = BTreeMap::new();
        crate::hashing::floating::prefetch(pins);
        for pin in pins {
            let before = crate::hashing::floating::used_once_count();
            let resolution = crate::hashing::floating::resolve(pin);
            if crate::hashing::floating::used_once_count() > before {
                self.used_once.insert(resolution.described.clone());
            }
            if pin.toolchain == "rust" && crate::hashing::floating::is_checksum(&resolution.value) {
                // By the toolchain rustup installs: `update-hashes` names its file so.
                own_rust_channels.insert(pin.rust_toolchain(), resolution.value.clone());
            }
            if let Some(release) = &resolution.release {
                // Node's by version alone, as older hash steps read them; Python's, uv's and Go's
                // under their toolchain (`python:3.12`).
                let key = if pin.toolchain == "node" {
                    pin.channel.clone()
                } else {
                    crate::hashing::floating::planned_key(&pin.toolchain, &pin.channel)
                };
                node_releases.insert(key, release.clone());
                if let Some(output) = &pin.output {
                    release_outputs.insert(output.clone(), release.clone());
                }
            }
            if pin.toolchain == crate::hashing::floating::IMAGE
                && !matches!(
                    crate::hashing::floating::ImageRef::parse(&pin.channel),
                    Ok(None)
                )
            {
                self.image_tags.insert(pin.channel.clone());
            }
            if pin.toolchain == crate::hashing::floating::ACTION {
                self.action_tags.insert(pin.channel.clone());
            }
            hasher.update(b"\0floating\0");
            hasher.update(pin.toolchain.as_bytes());
            hasher.update([0u8]);
            hasher.update(pin.channel.as_bytes());
            hasher.update([0u8]);
            hasher.update(resolution.value.as_bytes());
            also_hashed.push(resolution.described);
        }
        Resolved {
            node_releases,
            release_outputs,
            own_rust_channels,
        }
    }
}

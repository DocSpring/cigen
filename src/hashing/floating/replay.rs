//! What one replay knows about floating pins across its commits: the release indexes it fetched
//! once, every pin it met, and whether it counts image tags as never changing.

use super::{FloatingPin, IMAGE, INDEX_TIMEOUT, ImageRef, ManifestIndex, NodeIndex, node, rust};
use std::cell::{OnceCell, RefCell};
use std::collections::BTreeSet;

/// What one replay knows about floating pins: Rust's manifest index and Node's release index,
/// each fetched the first time a commit needs it, and every pin it met.
#[derive(Default)]
pub struct ReplayChannels {
    index: OnceCell<std::result::Result<ManifestIndex, String>>,
    node_index: OnceCell<std::result::Result<NodeIndex, String>>,
    seen: RefCell<BTreeSet<String>>,
    /// The image references met that name a tag, not a digest.
    images: RefCell<BTreeSet<String>>,
    /// Count image tags as never changing (`--assume-fixed-images`), for an upper bound. By
    /// default replay can't know a tag's past digests, so a job with one runs on every commit.
    assume_fixed_images: bool,
    /// Count command inputs' outputs as never changing (`--assume-fixed-commands`). By default
    /// replay can't know what a command printed in the past, so a job with one runs every time.
    assume_fixed_commands: bool,
}

impl ReplayChannels {
    /// Channels for a replay that counts image tags as never changing.
    pub fn assuming_fixed_images() -> Self {
        Self {
            assume_fixed_images: true,
            ..Self::default()
        }
    }

    /// These channels, counting command inputs' outputs as never changing.
    pub fn assuming_fixed_commands(self) -> Self {
        Self {
            assume_fixed_commands: true,
            ..self
        }
    }

    pub(in crate::hashing) fn assume_fixed_commands(&self) -> bool {
        self.assume_fixed_commands
    }

    pub(super) fn assume_fixed_images(&self) -> bool {
        self.assume_fixed_images
    }

    /// Why fetching a release list failed, if one was needed and did: which list, and the
    /// error.
    pub fn error(&self) -> Option<String> {
        let failed =
            |list: &str, error: Option<&String>| error.map(|error| format!("{list} ({error})"));
        failed(
            "Rust's release list",
            self.index.get().and_then(|index| index.as_ref().err()),
        )
        .or_else(|| {
            failed(
                "Node's release index",
                self.node_index.get().and_then(|index| index.as_ref().err()),
            )
        })
    }

    /// The channels met, as `<toolchain> <channel>`.
    pub fn seen(&self) -> Vec<String> {
        self.seen.borrow().iter().cloned().collect()
    }

    pub(super) fn index(&self) -> std::result::Result<&ManifestIndex, &str> {
        self.index
            .get_or_init(|| rust::fetch_index().map_err(|error| format!("{error:#}")))
            .as_ref()
            .map_err(String::as_str)
    }

    pub(super) fn node_index(&self) -> std::result::Result<&NodeIndex, &str> {
        self.node_index
            .get_or_init(|| node::fetch_index(INDEX_TIMEOUT).map_err(|error| format!("{error:#}")))
            .as_ref()
            .map_err(String::as_str)
    }

    /// The image references met that name a tag (`rust:latest`), not a digest.
    pub fn images(&self) -> Vec<String> {
        self.images.borrow().iter().cloned().collect()
    }

    pub(super) fn meet(&self, pin: &FloatingPin) {
        if pin.toolchain == IMAGE {
            if !matches!(ImageRef::parse(&pin.channel), Ok(None)) {
                self.images.borrow_mut().insert(pin.channel.clone());
            }
            return;
        }
        self.seen
            .borrow_mut()
            .insert(format!("{} {}", pin.toolchain, pin.channel));
    }
}

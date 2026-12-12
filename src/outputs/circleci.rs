//! The CircleCI steps a job that needs a producer gets, by the names and keys both the provider
//! (which writes them) and `cigen plan --circleci-continue` (which fills or drops them) use.
//!
//! The generated config holds both ways to get the outputs: the workspace attach, for a producer
//! that runs, and a cache restore, for one the plan skips. Its restore keys hold [`UNPLANNED`] in
//! place of the producer's checksum, so a config the plan didn't rewrite restores nothing. The
//! plan writes the checksum of each skipped producer's hash into its keys, and marks the unpack
//! as skipped, and drops each restore whose producer runs, and the attach when every producer the
//! job takes outputs from was skipped.

use base64::Engine;
use sha2::{Digest, Sha256};

/// Where every producer's tar is attached from the workspace.
pub const WORKSPACE_DIR: &str = "/tmp/cigen/workspace";

/// What stands for the checksum in a restore key the plan hasn't filled. CircleCI's checksum is
/// base64, with no `-` in it, so `<prefix>-unplanned-branch:` is never a real entry's prefix.
pub const UNPLANNED: &str = "unplanned";

/// The cache restore of `producer`'s outputs.
pub fn restore_name(producer: &str) -> String {
    format!("Restore {producer}'s outputs")
}

/// The unpack of `producer`'s outputs.
pub fn unpack_name(producer: &str) -> String {
    format!("Unpack {producer}'s outputs")
}

/// The start of every outputs entry key of `producer`, before its checksum.
pub fn key_start(producer: &str) -> String {
    format!("cigen-outputs-v1-{producer}-")
}

/// CircleCI's `{{ checksum "<file>" }}` of a file holding `bytes`: base64 of its SHA-256.
pub fn checksum(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(Sha256::digest(bytes))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_checksum_is_padded_base64_with_no_dash() {
        let sum = super::checksum(b"abc\n");
        assert_eq!(sum.len(), 44);
        assert!(sum.ends_with('='));
        assert!(!sum.contains('-'));
    }
}

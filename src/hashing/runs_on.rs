//! A GitHub job whose `runs-on` is an expression and that states its platform
//! (`runner_platform`). The expression's text is in the job's definition, but not what it
//! resolves to: a repository variable that moves the job from `ubuntu-latest` to
//! `windows-latest` changes no file and no config. So the planner's hashes step and the job's
//! own hash step evaluate it (`${{ toJSON(<expression>) }}`, the same text in both) and pass the
//! result (`--runs-on JOB=VALUE`), which goes into the job's digest, and through it into the
//! digest of every job that needs it. Without a value (a local `cigen hash`), a marker goes in
//! instead, so no hash computed without the value matches one computed with it.

use sha2::{Digest, Sha256};

/// Mixes what the job's `runs-on` resolved to into its digest, and says what it mixed.
pub(super) fn mix(hasher: &mut Sha256, value: Option<&str>) -> String {
    hasher.update(b"\0runs-on\0");
    match value {
        Some(value) => {
            hasher.update(b"resolved\0");
            hasher.update(value.as_bytes());
            format!("what its runs-on resolved to in the run ({value})")
        }
        None => {
            hasher.update(b"unresolved");
            "a marker for its runs-on, which resolves only in a run (`--runs-on`)".to_string()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn digest(value: Option<&str>) -> Vec<u8> {
        let mut hasher = Sha256::new();
        mix(&mut hasher, value);
        hasher.finalize().to_vec()
    }

    #[test]
    fn each_resolution_hashes_apart_and_none_matches_a_value() {
        let linux = digest(Some("\"ubuntu-latest\""));
        assert_ne!(linux, digest(Some("\"windows-latest\"")));
        assert_ne!(linux, digest(None));
        assert_ne!(digest(Some("unresolved")), digest(None));
        assert_eq!(linux, digest(Some("\"ubuntu-latest\"")));
    }
}

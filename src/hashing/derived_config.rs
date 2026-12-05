//! The config parts a job depends on beyond its own definition (`inputs::Derived::config`),
//! as they go into its hash. A module's entry (`module:<position>:<name>`) holds its parameters
//! and expansions; each parameter's source is hashed on its own too, so this is the backstop
//! that keeps a parameter in the hash if that ever stops.

use sha2::{Digest, Sha256};

/// Adds every `(label, canonical JSON)` entry to `hasher`, each with its label.
pub(super) fn update(hasher: &mut Sha256, entries: &[(String, String)]) {
    for (label, json) in entries {
        hasher.update(b"\0derived\0");
        hasher.update(label.as_bytes());
        hasher.update([0u8]);
        hasher.update(json.as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use super::update;
    use sha2::{Digest, Sha256};

    fn digest(entries: &[(&str, &str)]) -> Vec<u8> {
        let entries: Vec<(String, String)> = entries
            .iter()
            .map(|(label, json)| (label.to_string(), json.to_string()))
            .collect();
        let mut hasher = Sha256::new();
        update(&mut hasher, &entries);
        hasher.finalize().to_vec()
    }

    #[test]
    fn a_module_entry_alone_changes_the_hash() {
        let base = [
            ("command:setup", r#"{"steps":[]}"#),
            ("module:0:node", r#"{"version":"22"}"#),
        ];
        let changed = [
            ("command:setup", r#"{"steps":[]}"#),
            ("module:0:node", r#"{"version":"24"}"#),
        ];
        assert_ne!(digest(&base), digest(&changed));
        assert_ne!(
            digest(&base),
            digest(&base[..1]),
            "dropping the module entry"
        );
        let moved = [
            ("command:setup", r#"{"steps":[]}"#),
            ("module:1:node", r#"{"version":"22"}"#),
        ];
        assert_ne!(digest(&base), digest(&moved), "the label is hashed");
    }
}

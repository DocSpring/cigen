//! The pins of the actions cigen writes into a job's generated steps (`crate::actions`), in its
//! hash. Between two builds of one cigen version, a pin bump reruns only the jobs whose steps use
//! that action; a cigen release reruns every job anyway, since each hash covers cigen's version.

use crate::schema::CigenConfig;
use sha2::{Digest, Sha256};

/// Hashes the pins the job uses, and names them in `also_hashed`. `derived_config` is the job's
/// derived config (`crate::inputs::Derived::config`), whose `module:` entries say which modules'
/// actions its steps run.
pub(super) fn update(
    hasher: &mut Sha256,
    config: &CigenConfig,
    derived_config: &[(String, String)],
    also_hashed: &mut Vec<String>,
) {
    let module_entries: Vec<&str> = derived_config
        .iter()
        .filter(|(label, _)| label.starts_with("module:"))
        .map(|(_, json)| json.as_str())
        .collect();
    let github = config.providers.iter().any(|provider| provider == "github");
    let pins = crate::actions::used_by(crate::actions::table(), github, &module_entries);
    for (_, uses, _) in &pins {
        hasher.update(b"\0action-pin\0");
        hasher.update(uses.as_bytes());
    }
    if !pins.is_empty() {
        let named: Vec<String> = pins
            .iter()
            .map(|(_, uses, tag)| format!("`{}` {tag}", uses.split('@').next().unwrap_or(uses)))
            .collect();
        also_hashed.push(format!(
            "the actions cigen writes for it: {}",
            named.join(", ")
        ));
    }
}

#[cfg(test)]
mod tests;

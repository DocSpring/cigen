//! The planner's checkout: sparse and blobless. The planner reads only the config and the files
//! planning asks about, and cigen reads a file the checkout left out from git (`cigen::tree`),
//! fetching its blob when the clone lacks it. So the planner checks out, in cone mode, the
//! config's folder, `.cigen/`, cigen's shared scripts (`.github/cigen/`) and the folders the
//! command inputs read, with every file at the root, and fetches no other blob until it reads
//! one.
//!
//! The checkout leaves no credentials (`persist-credentials: false`), so the hash step passes the
//! run's token as `CIGEN_CHECKOUT_TOKEN`, which cigen sends only with a blob fetch to the https
//! remote the checkout came from.
use cigen::tree::TOKEN_VAR;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};

/// The folders of the planner's sparse checkout, from the checkout's root: the config's folder
/// (`config_file` itself when it's a folder, as `.cigen` is), the project's `.cigen/`, and
/// `.github/cigen/`, and the folders the plan's command inputs read (`reads`, from the project).
/// `base_dir` is the project's path from the checkout's root.
pub(crate) fn sparse_set(config_file: &str, base_dir: &str, reads: &[String]) -> Vec<String> {
    let in_project = |path: &str| match base_dir.trim_matches('/') {
        "" | "." => path.to_string(),
        base => format!("{base}/{path}"),
    };
    let config = config_file.trim_matches('/');
    let is_file = config.ends_with(".yml") || config.ends_with(".yaml");
    let folder = if is_file {
        config.rsplit_once('/').map(|(folder, _)| folder)
    } else {
        Some(config)
    };
    let mut set = BTreeSet::new();
    if let Some(folder) = folder.filter(|folder| !folder.is_empty() && *folder != ".") {
        set.insert(in_project(folder));
    }
    set.insert(in_project(".cigen"));
    set.insert(".github/cigen".to_string());
    for folder in reads {
        set.insert(in_project(folder));
    }
    set.into_iter().collect()
}

/// The planner's checkout options: `shared` (those every planned job sets that change its
/// files), plus the sparse set and `filter: blob:none` unless the jobs set a filter of their own.
/// An empty `set` leaves `shared` as it is.
pub(crate) fn checkout(
    shared: &BTreeMap<String, String>,
    set: &[String],
) -> BTreeMap<String, String> {
    let mut options = shared.clone();
    if set.is_empty() {
        return options;
    }
    let text = serde_yaml::to_string(&Value::String(set.join("\n"))).expect("a string serializes");
    options.insert("sparse-checkout".to_string(), text.trim_end().to_string());
    options
        .entry("filter".to_string())
        .or_insert_with(|| "blob:none".to_string());
    options
}

/// The hash step's environment for a sparse checkout: the run's token for blob fetches.
pub(crate) fn token_env(env: &mut Mapping) {
    env.insert(TOKEN_VAR.into(), "${{ github.token }}".into());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_set_holds_the_config_cigen_and_the_shared_scripts() {
        assert_eq!(sparse_set(".cigen", "", &[]), [".cigen", ".github/cigen"]);
        assert_eq!(
            sparse_set(".cigen", "app", &["versions".into()]),
            [".github/cigen", "app/.cigen", "app/versions"]
        );
        assert_eq!(
            sparse_set("cigen.yml", ".", &[]),
            [".cigen", ".github/cigen"]
        );
        assert_eq!(
            sparse_set("ci/cigen.yml", "", &[]),
            [".cigen", ".github/cigen", "ci"]
        );
        assert_eq!(
            sparse_set(".cigen", "packages/app", &[]),
            [".github/cigen", "packages/app/.cigen"]
        );
        assert_eq!(
            sparse_set("ci/build.yaml", "packages/app/", &[]),
            [".github/cigen", "packages/app/.cigen", "packages/app/ci"]
        );
    }

    #[test]
    fn the_checkout_is_sparse_and_blobless_unless_the_jobs_set_a_filter() {
        let set = sparse_set(".cigen", "", &[]);
        let options = checkout(&BTreeMap::new(), &set);
        assert_eq!(options["filter"], "blob:none");
        let parsed: Value = serde_yaml::from_str(&options["sparse-checkout"]).unwrap();
        assert_eq!(parsed, Value::String(".cigen\n.github/cigen".into()));

        let shared = BTreeMap::from([("filter".to_string(), "tree:0".to_string())]);
        assert_eq!(checkout(&shared, &set)["filter"], "tree:0");
        assert_eq!(checkout(&shared, &[]), shared);
    }
}

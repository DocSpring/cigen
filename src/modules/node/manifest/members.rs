//! Which `package.json` files under `path` the install reads: the workspace's members, from
//! `package.json`'s `workspaces` and `pnpm-workspace.yaml`'s `packages`, in `path` and each folder
//! above it. Other manifests (test fixtures, examples, a committed `node_modules`) aren't read.
use crate::modules::in_path;
use crate::modules::paths::dirs_up;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use std::path::Path;

/// One workspace: its folder, and the globs (relative to it) its members match or are left out by.
struct Workspace {
    dir: String,
    members: GlobSet,
    excluded: GlobSet,
}

pub(super) struct Members(Vec<Workspace>);

impl Members {
    pub(super) fn find(root: &Path, path: &str) -> anyhow::Result<Self> {
        let mut workspaces = Vec::new();
        for dir in dirs_up(path) {
            let mut globs = Vec::new();
            if let Some(json) = read(root, &in_path(&dir, "package.json"))?
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            {
                let listed = json
                    .get("workspaces")
                    .map(|value| value.get("packages").unwrap_or(value));
                for glob in listed
                    .and_then(|value| value.as_array())
                    .into_iter()
                    .flatten()
                {
                    globs.extend(glob.as_str().map(str::to_string));
                }
            }
            if let Some(yaml) = read(root, &in_path(&dir, "pnpm-workspace.yaml"))?
                .and_then(|text| serde_yaml::from_str::<serde_yaml::Value>(&text).ok())
            {
                let listed = yaml.get("packages").and_then(|value| value.as_sequence());
                for glob in listed.into_iter().flatten() {
                    globs.extend(glob.as_str().map(str::to_string));
                }
            }
            if !globs.is_empty() {
                workspaces.push(workspace(dir, &globs));
            }
        }
        Ok(Self(workspaces))
    }

    /// Whether the package in `dir` (relative to the project root) is a workspace member.
    pub(super) fn contains(&self, dir: &str) -> bool {
        self.0.iter().any(|workspace| {
            let relative = if workspace.dir == "." {
                Some(dir)
            } else {
                dir.strip_prefix(&format!("{}/", workspace.dir))
            };
            relative.is_some_and(|relative| {
                workspace.members.is_match(relative) && !workspace.excluded.is_match(relative)
            })
        })
    }
}

fn read(root: &Path, file: &str) -> anyhow::Result<Option<String>> {
    crate::tree::read_to_string(root, Path::new(file))
}

fn workspace(dir: String, globs: &[String]) -> Workspace {
    let mut members = GlobSetBuilder::new();
    let mut excluded = GlobSetBuilder::new();
    for glob in globs {
        let (set, glob) = match glob.strip_prefix('!') {
            Some(glob) => (&mut excluded, glob),
            None => (&mut members, glob.as_str()),
        };
        let glob = glob.trim_start_matches("./").trim_end_matches('/');
        // A glob cigen can't read matches nothing: that package's manifest is read leniently,
        // and it's hashed as a `package.json` either way.
        if let Ok(glob) = GlobBuilder::new(glob).literal_separator(true).build() {
            set.add(glob);
        }
    }
    let build = |set: GlobSetBuilder| set.build().unwrap_or_else(|_| GlobSet::empty());
    Workspace {
        dir,
        members: build(members),
        excluded: build(excluded),
    }
}

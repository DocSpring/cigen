//! Packages `npx`, `npm exec` and `bunx` run (#715). Each runs the installed copy of a package
//! when the project's tree has one, and fetches the registry's current version otherwise: npm
//! reads `node_modules`, not `package.json`, so a declared package nobody installed is fetched
//! too (#725's review).
//!
//! So a step that runs one is placed only when a `package.json` where the step runs (its
//! directory, or one above it up to the root) declares the package, and an install ran there
//! earlier in the job: in an earlier step, in the step itself before the runner, or in a step a
//! module adds. A workspace root's install counts for its packages below it. The lockfiles of
//! the declaring directory and every one above it are then hashed, since they fix what the
//! install put in `node_modules`. Anything else makes the job always run.
//!
//! A bin named apart from its package (`npx tsc` runs typescript's) is found in the lockfiles
//! that record bins (`package-lock.json`, Yarn 2+'s `yarn.lock`, `bun.lock`), in a short table,
//! or by its name: a declared package whose last name (`@biomejs/biome`, `firebase-tools`,
//! `@lhci/cli` by its scope) is the bin's, with `-cli` or `-tools` dropped. With
//! `pnpm-lock.yaml`, only a package it marks `hasBin` counts. A bin none of these finds is
//! refused; naming the package with `-p` reads it (`npx -p @commitlint/cli commitlint`).

use super::Walk;
use crate::inputs::LOCKFILES;
use crate::inputs::paths::Node;
use std::collections::BTreeSet;
use std::path::Path;

use serde_json::Value;

/// Programs named apart from the package that installs them, where no lockfile says so and the
/// names don't match (`npx tsc` runs typescript's).
const BINS: &[(&str, &[&str])] = &[
    ("tsc", &["typescript"]),
    ("tsserver", &["typescript"]),
    ("playwright", &["@playwright/test", "playwright"]),
    ("ng", &["@angular/cli"]),
    ("changeset", &["@changesets/cli"]),
    ("cdk", &["aws-cdk"]),
    ("svelte-kit", &["@sveltejs/kit"]),
    ("vue-cli-service", &["@vue/cli-service"]),
    ("nest", &["@nestjs/cli"]),
    ("vsce", &["@vscode/vsce"]),
    ("eas", &["eas-cli"]),
    ("sentry-cli", &["@sentry/cli"]),
    ("markdownlint", &["markdownlint-cli"]),
    ("attw", &["@arethetypeswrong/cli"]),
    ("tailwindcss", &["tailwindcss", "@tailwindcss/cli"]),
    ("docusaurus", &["@docusaurus/core"]),
];

/// The dependency lists of a `package.json` whose packages get installed.
const DEPENDENCIES: &[&str] = &["dependencies", "devDependencies", "optionalDependencies"];

impl Walk<'_> {
    /// Notes the installs among `nodes`, run in `dirs` (the directories a step may be in), and
    /// says why a runner among them is refused, if one is. The lockfiles behind each package it
    /// reads join the job's files.
    ///
    /// An install before any move ran in `start`, where the step starts. One after a move ran in
    /// the one other directory of `here` (where the step starts and its moves reach), when
    /// there's only one; otherwise cigen can't tell where, and it counts nowhere.
    pub(super) fn node_packages(
        &mut self,
        root: &Path,
        start: &str,
        here: &BTreeSet<String>,
        dirs: &BTreeSet<String>,
        nodes: &[Node],
    ) -> Option<String> {
        let moved_to = {
            let mut others = here.iter().filter(|dir| *dir != start);
            match (others.next(), others.next()) {
                (Some(dir), None) => Some(dir.clone()),
                _ => None,
            }
        };
        let mut installed_here = Vec::new();
        let mut refused = None;
        for node in nodes {
            let bin = match node {
                Node::Install { moved: false } => {
                    installed_here.push(start.to_string());
                    continue;
                }
                Node::Install { moved: true } => {
                    installed_here.extend(moved_to.clone());
                    continue;
                }
                Node::Run { bin, workspace } => (bin, workspace),
            };
            let (bin, workspace) = bin;
            // `npm exec --workspace packages/web` runs in that workspace too.
            let mut dirs = dirs.clone();
            if let Some(workspace) = workspace {
                let workspace = workspace.trim_start_matches("./").trim_matches('/');
                dirs.extend(here.iter().map(|dir| in_dir(dir, workspace)));
            }
            let Some(declared) = declaring(root, &dirs, bin) else {
                refused.get_or_insert(format!(
                    "{} (`{bin}`, which no `package.json` where the step runs declares)",
                    crate::inputs::paths::package_download()
                ));
                continue;
            };
            if !(self.installed.iter().chain(&installed_here))
                .any(|dir| covers(root, dir, &declared))
            {
                refused.get_or_insert(format!(
                    "{} (`{bin}`, which `{}` declares but no earlier install puts in \
                     `node_modules`, so the runner fetches the newest release)",
                    crate::inputs::paths::package_download(),
                    in_dir(&declared, "package.json")
                ));
                continue;
            }
            for dir in chain([&declared]) {
                for lockfile in LOCKFILES {
                    let path = in_dir(&dir, lockfile);
                    if crate::tree::is_file(root, Path::new(&path)).unwrap_or(false) {
                        self.files.insert(path);
                    }
                }
            }
        }
        self.installed.extend(installed_here);
        refused
    }

    /// Notes each directory a module's command installs node packages in (`cd web && npm ci`).
    pub(super) fn module_installs(&mut self, run: &str) {
        let mut dir = String::new();
        for part in run.split("&&") {
            let words: Vec<&str> = part.split_whitespace().collect();
            match words.as_slice() {
                ["cd", to] => dir = to.trim_start_matches("./").trim_matches('/').to_string(),
                [program, rest @ ..] if crate::inputs::paths::installs_packages(program, rest) => {
                    self.installed.insert(match dir.as_str() {
                        "." => String::new(),
                        dir => dir.to_string(),
                    });
                }
                _ => {}
            }
        }
    }
}

impl Walk<'_> {
    /// The lockfiles that fix `relative` when it's under a `node_modules` an earlier install in
    /// the job filled (`web/node_modules/.bin/eslint` after `npm ci` in `web`, or in a workspace
    /// root above it), else `None`.
    pub(super) fn installed_lockfiles(&self, root: &Path, relative: &str) -> Option<Vec<String>> {
        let parts: Vec<&str> = relative.split('/').collect();
        let at = parts.iter().position(|part| *part == "node_modules")?;
        let dir = parts[..at].join("/");
        if !self
            .installed
            .iter()
            .any(|installed| covers(root, installed, &dir))
        {
            return None;
        }
        let lockfiles = (chain([&dir]).into_iter())
            .flat_map(|dir| LOCKFILES.iter().map(move |lockfile| in_dir(&dir, lockfile)))
            .filter(|path| crate::tree::is_file(root, Path::new(path)).unwrap_or(false))
            .collect();
        Some(lockfiles)
    }
}

/// Whether an install in `dir` fills the `node_modules` a package `declared` declares runs
/// from: the same directory, or a workspace root above it.
fn covers(root: &Path, dir: &str, declared: &str) -> bool {
    let dir = dir.trim_matches('/');
    if dir == declared {
        return true;
    }
    let above = dir.is_empty() || declared.starts_with(&format!("{dir}/"));
    above
        && (crate::tree::is_file(root, Path::new(&in_dir(dir, "pnpm-workspace.yaml")))
            .unwrap_or(false)
            || read_json(root, &in_dir(dir, "package.json"))
                .is_some_and(|json| !json["workspaces"].is_null()))
}

/// The nearest directory, of `dirs` and those above them, whose `package.json` declares the
/// package that provides `bin`.
fn declaring(root: &Path, dirs: &BTreeSet<String>, bin: &str) -> Option<String> {
    let mut chain: Vec<String> = chain(dirs).into_iter().collect();
    // Deepest first, as npm looks.
    chain.sort_by_key(|dir| std::cmp::Reverse(depth(dir)));
    chain.into_iter().find(|dir| provides(root, dir, bin))
}

/// How many directories deep `dir` is: 0 for the root.
fn depth(dir: &str) -> usize {
    match dir {
        "" => 0,
        dir => dir.matches('/').count() + 1,
    }
}

/// Whether `dir`'s `package.json` declares a package that provides `bin`.
fn provides(root: &Path, dir: &str, bin: &str) -> bool {
    let Some(json) = read_json(root, &in_dir(dir, "package.json")) else {
        return false;
    };
    // A bin the lockfile lists, even where the `package.json` declares nothing itself (a
    // workspace root, whose packages' bins land in its `node_modules`, #725's review).
    if lockfile_bins(root, dir).contains(bin) {
        return true;
    }
    let names: BTreeSet<String> = DEPENDENCIES
        .iter()
        .flat_map(|list| json[list].as_object().into_iter().flatten())
        .map(|(name, _)| name.clone())
        .collect();
    let table = BINS.iter().find(|(name, _)| *name == bin);
    if names.contains(bin)
        || table.is_some_and(|(_, packages)| packages.iter().any(|name| names.contains(*name)))
    {
        return true;
    }
    // A package named for the bin, where pnpm's lockfile, if there is one, says it has bins.
    let with_bins = pnpm_has_bin(root, dir);
    names.iter().any(|name| {
        named_for(name, bin) && with_bins.as_ref().is_none_or(|with| with.contains(name))
    })
}

/// Whether the package `name` is named for `bin`: its last name, or the scope of a `cli`
/// package, with `-cli` or `-tools` dropped (`@biomejs/biome`, `firebase-tools`, `@lhci/cli`).
fn named_for(name: &str, bin: &str) -> bool {
    let (scope, last) = match name.strip_prefix('@').and_then(|rest| rest.split_once('/')) {
        Some((scope, last)) => (Some(scope), last),
        None => (None, name),
    };
    let bare = |text: &str| {
        text.strip_suffix("-cli")
            .or_else(|| text.strip_suffix("-tools"))
            .unwrap_or(text)
            .to_string()
    };
    let last = bare(last);
    last == bin || (last == "cli" && scope.is_some_and(|scope| bare(scope) == bin))
}

/// The bins the lockfiles in `dir` record: `package-lock.json`'s `bin` maps, Yarn 2+'s `bin:`
/// blocks and `bun.lock`'s `"bin"` maps.
fn lockfile_bins(root: &Path, dir: &str) -> BTreeSet<String> {
    let mut bins = BTreeSet::new();
    if let Some(lock) = read_json(root, &in_dir(dir, "package-lock.json")) {
        for (_, package) in lock["packages"].as_object().into_iter().flatten() {
            let named = package["bin"].as_object().into_iter().flatten();
            bins.extend(named.map(|(bin, _)| bin.clone()));
        }
    }
    if let Some(text) = read_text(root, &in_dir(dir, "yarn.lock")) {
        let mut in_bin = false;
        for line in text.lines() {
            if line == "  bin:" {
                in_bin = true;
            } else if in_bin && let Some(entry) = line.strip_prefix("    ") {
                let bin = entry.split_once(':').map(|(bin, _)| bin.trim_matches('"'));
                bins.extend(bin.map(str::to_string));
            } else {
                in_bin = false;
            }
        }
    }
    if let Some(text) = read_text(root, &in_dir(dir, "bun.lock")) {
        let open = "\"bin\": {";
        for (at, _) in text.match_indices(open) {
            let body = &text[at + open.len()..];
            let body = &body[..body.find('}').unwrap_or(body.len())];
            bins.extend(
                (body.split(','))
                    .filter_map(|entry| entry.split_once(':'))
                    .map(|(bin, _)| bin.trim().trim_matches('"').to_string())
                    .filter(|bin| !bin.is_empty()),
            );
        }
    }
    bins
}

/// The packages `pnpm-lock.yaml` in `dir` marks `hasBin: true`, or `None` without one.
fn pnpm_has_bin(root: &Path, dir: &str) -> Option<BTreeSet<String>> {
    let text = read_text(root, &in_dir(dir, "pnpm-lock.yaml"))?;
    let mut names = BTreeSet::new();
    let mut current = None;
    for line in text.lines() {
        if let Some(key) = line.strip_prefix("  ").filter(|key| !key.starts_with(' ')) {
            // `/name@1.0.0:`, `'@s/name@1.0.0':` or `name@1.0.0(peer@2):`.
            let key = key.trim_end_matches(':').trim_matches('\'');
            let key = key.trim_start_matches('/');
            let key = key.split('(').next().unwrap_or(key);
            current = Some(crate::inputs::paths::package_name(key).to_string());
        } else if line.trim() == "hasBin: true" {
            names.extend(current.clone());
        }
    }
    Some(names)
}

/// Each of `dirs` and every directory above one, up to the root (`""`).
fn chain<'a>(dirs: impl IntoIterator<Item = &'a String>) -> BTreeSet<String> {
    let mut chain = BTreeSet::new();
    for dir in dirs {
        let mut dir = dir.trim_matches('/');
        loop {
            chain.insert(dir.to_string());
            match dir.rfind('/') {
                Some(at) => dir = &dir[..at],
                None if !dir.is_empty() => dir = "",
                None => break,
            }
        }
    }
    chain
}

/// The project path of `name` in `dir`.
fn in_dir(dir: &str, name: &str) -> String {
    match dir {
        "" => name.to_string(),
        dir => format!("{dir}/{name}"),
    }
}

fn read_text(root: &Path, path: &str) -> Option<String> {
    crate::tree::read_to_string(root, Path::new(path)).ok()?
}

/// The JSON in the project file `path`, when it's there and parses.
fn read_json(root: &Path, path: &str) -> Option<Value> {
    serde_json::from_str(&read_text(root, path)?).ok()
}

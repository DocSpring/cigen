//! The `ruby` module: Ruby, Bundler, a frozen `bundle install` and the gem cache.
use super::save_branch::SaveBranch;
use super::{
    Context, Expansion, Module, ModuleSpec, Parameter, in_path, module_path, parse_params, paths,
    shell,
};
use anyhow::{Result, bail};
use serde::Deserialize;
use serde_yaml::Mapping;

mod expand;
mod image;
mod lockfile;
mod version;

use version::Version;

pub const SPEC: ModuleSpec = ModuleSpec {
    name: "ruby",
    summary: "Installs Ruby, runs a frozen `bundle install` and caches the installed gems.",
    family: "ruby",
    providers: &["circleci", "github"],
    reads_hashed: false,
    requires: &[],
    parameters: &[
        Parameter {
            name: "version",
            default: "what `.ruby-version` or `.tool-versions` in `path` or the nearest folder above it says, else an error",
            meaning: "a Ruby version (`3.4.1`, `3.4`, `jruby-9.4`), or `preinstalled` for the Ruby the image or runner already has; version files beside it must name the same version",
        },
        Parameter {
            name: "install",
            default: "`true`",
            meaning: "run `bundle install` with the lockfile frozen",
        },
        Parameter {
            name: "cache",
            default: "`true`",
            meaning: "cache the installed gems",
        },
        Parameter {
            name: "without",
            default: "`[]`",
            meaning: "Bundler groups to leave out (`BUNDLE_WITHOUT`), such as `[development]`",
        },
        Parameter {
            name: "with",
            default: "`[]`",
            meaning: "optional Bundler groups to install too (`BUNDLE_WITH`), such as `[pam_authentication]`",
        },
        Parameter {
            name: "only",
            default: "`[]`",
            meaning: "install only these Bundler groups (`BUNDLE_ONLY`), such as `[default, test]`; not with `with` or `without`",
        },
        Parameter {
            name: "path",
            default: "`.`",
            meaning: "the directory holding the `Gemfile`",
        },
        Parameter {
            name: "save_branch",
            default: "the repository's default branch: on CircleCI, `default_branch`",
            meaning: "on GitHub, the only branch that saves the gem cache, which other branches restore; on CircleCI, the only branch whose saved gems other branches restore. `\"*\"`: every branch saves (GitHub only)",
        },
    ],
    readme: include_str!("README.md"),
    skill: include_str!("SKILL.md"),
    load,
};

/// Files in `path` and each folder above it that Bundler reads when it installs.
const CONFIG_FILES: &[&str] = &[
    "Gemfile",
    "Gemfile.lock",
    "gems.rb",
    "gems.locked",
    "*.gemspec",
    ".bundle/config",
    ".ruby-version",
    ".tool-versions",
];

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Params {
    #[serde(default)]
    version: Option<String>,
    #[serde(default = "yes")]
    install: bool,
    #[serde(default = "yes")]
    cache: bool,
    #[serde(default)]
    without: Vec<String>,
    #[serde(default)]
    with: Vec<String>,
    #[serde(default)]
    only: Vec<String>,
    #[serde(default = "dot")]
    path: String,
    #[serde(default)]
    save_branch: Option<String>,
}

fn yes() -> bool {
    true
}

fn dot() -> String {
    ".".to_string()
}

struct Ruby {
    path: String,
    version: Version,
    install: bool,
    cache: bool,
    without: Vec<String>,
    with: Vec<String>,
    only: Vec<String>,
    /// The Gemfile and its lockfile, relative to the project root.
    gemfile: String,
    lockfile: String,
    /// Input patterns for the gemspecs of the lockfile's path gems, which Bundler reads.
    path_gems: Vec<String>,
    /// The branches that save gems on GitHub; on CircleCI, the only branch other branches
    /// restore gems from.
    save_branch: SaveBranch,
    /// The CircleCI image's problem with the version, found when loading and reported only
    /// when expanding for CircleCI, so a GitHub-only config never sees it.
    circleci_image_error: Option<String>,
}

fn load(params: &Mapping, context: &Context) -> Result<Box<dyn Module>> {
    Ok(Box::new(load_ruby(params, context)?))
}

fn load_ruby(params: &Mapping, context: &Context) -> Result<Ruby> {
    let root = context.root;
    let params: Params = parse_params(params)?;
    let path = module_path(&params.path, root)?;
    let (gemfile, lockfile) = gemfile(root, &path)?;
    let version = version::detect(root, &path, params.version.as_deref())?;
    if (params.install || params.cache)
        && !crate::tree::is_file(root, std::path::Path::new(&lockfile))?
    {
        bail!(
            "there's no `{lockfile}`, which a frozen install and the cache need; commit it, or set `install: false` and `cache: false`"
        );
    }
    if params.cache && !params.install {
        bail!(
            "`cache: true` caches what `bundle install` installs; set `install: true`, or `cache: false`"
        );
    }
    for (name, groups) in [
        ("without", &params.without),
        ("with", &params.with),
        ("only", &params.only),
    ] {
        for group in groups {
            shell::check_token(name, group, "")?;
        }
    }
    if !params.only.is_empty() && !(params.with.is_empty() && params.without.is_empty()) {
        bail!("`only` names every group to install; set `only`, or `with` and `without`, not both");
    }
    let save_branch =
        SaveBranch::parse(params.save_branch.as_deref(), None, context.default_branch)?;
    let path_gems = match crate::tree::read_to_string(root, std::path::Path::new(&lockfile))? {
        Some(text) => lockfile::gemspec_inputs(&text, &lockfile, &path)?,
        None => Vec::new(),
    };
    let circleci_image_error = image::circleci_image_error(context.image, &version);
    Ok(Ruby {
        path,
        version,
        install: params.install,
        cache: params.cache,
        without: params.without,
        with: params.with,
        only: params.only,
        gemfile,
        lockfile,
        path_gems,
        save_branch,
        circleci_image_error,
    })
}

/// The Gemfile in `path` (`Gemfile`, or `gems.rb`) and its lockfile.
fn gemfile(root: &std::path::Path, path: &str) -> Result<(String, String)> {
    let mut found: Vec<(String, String)> = Vec::new();
    for (file, lock) in [("Gemfile", "Gemfile.lock"), ("gems.rb", "gems.locked")] {
        let (file, lock) = (in_path(path, file), in_path(path, lock));
        if crate::tree::is_file(root, std::path::Path::new(&file))? {
            found.push((file, lock));
        }
    }
    match found.as_slice() {
        [] => match super::in_unchecked_submodule(root, path) {
            Some(error) => Err(error),
            None => {
                bail!("there's no `Gemfile` in `{path}`; set `path:` to the directory that has it")
            }
        },
        [one] => Ok(one.clone()),
        _ => bail!(
            "`{}` and `{}` are both in `{path}`, and Bundler refuses that; keep one",
            found[0].0,
            found[1].0
        ),
    }
}

impl Module for Ruby {
    fn missing_lockfile(
        &self,
        root: &std::path::Path,
    ) -> Option<super::lockfile_note::MissingLockfile> {
        // Bundler reads the lockfile beside the Gemfile (`Gemfile.lock`, or `gems.locked`).
        let name = self.lockfile.rsplit('/').next().unwrap_or(&self.lockfile);
        super::lockfile_note::MissingLockfile::unless_found(
            root,
            &self.path,
            &[name],
            false,
            "Bundler",
        )
    }

    fn resolved(&self) -> serde_json::Value {
        serde_json::json!({
            "path": self.path,
            "version": self.version.resolved(),
            "install": self.install,
            "cache": self.cache,
            "without": self.without,
            "with": self.with,
            "only": self.only,
            "gemfile": self.gemfile,
            "lockfile": self.lockfile,
            "path_gems": self.path_gems,
            "save_branch": self.save_branch.resolved(),
        })
    }

    fn inputs(&self) -> Vec<String> {
        // The version file is in `path` or the root, so this covers it.
        let mut inputs = paths::in_dirs_up(&self.path, CONFIG_FILES);
        inputs.extend(self.path_gems.iter().cloned());
        inputs.sort();
        inputs.dedup();
        inputs
    }

    fn expand(&self, provider: &str) -> Result<Expansion> {
        match provider {
            "github" => self.github(),
            "circleci" => self.circleci(),
            other => bail!("the ruby module doesn't support provider `{other}`"),
        }
    }
}

#[cfg(test)]
mod tests;

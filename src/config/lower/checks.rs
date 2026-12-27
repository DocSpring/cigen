//! Checks across the jobs of a config: the cigen install, input groups, `unclaimed` and the
//! pass store.

use crate::config::code::ErrorCode;
use crate::config::error::ConfigError;
use crate::config::layout::Document;
use crate::config::suggest;
use crate::schema::added_by;
use crate::schema::{CigenConfig, CigenInstall};
use std::collections::BTreeSet;

/// The job `cigen_install` names must exist (a job that failed to parse has its own error).
pub(super) fn check_cigen_install(
    config: &CigenConfig,
    broken: &BTreeSet<String>,
) -> Option<ConfigError> {
    let CigenInstall::Job(job) = &config.cigen_install else {
        return None;
    };
    if config.jobs.contains_key(job) || broken.contains(job) {
        return None;
    }
    Some(
        ConfigError::new(ErrorCode::UnknownJob, format!(
            "`cigen_install` names job `{job}`, which isn't defined"
        ))
        .at(&["cigen_install", "job"])
        .suggest(
            "Name the job that builds cigen and uploads it as the `cigen-bin` artifact, or use `cigen_install: release`.",
        ),
    )
}

pub(super) fn check_input_groups(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for name in config.input_groups.keys() {
        if let Err(error) = config.input_group_patterns(name) {
            errors.push(
                ConfigError::new(ErrorCode::InvalidInput, error.to_string())
                    .at(&["input_groups", name]),
            );
        }
    }
    for (name, patterns) in &config.input_groups {
        for pattern in patterns {
            if let Err(error) = crate::pathspec::check_input_pattern(pattern) {
                errors.push(
                    ConfigError::new(ErrorCode::InvalidInput, error.to_string())
                        .at(&["input_groups", name]),
                );
            }
        }
    }
    let groups: Vec<&str> = config.input_groups.keys().map(String::as_str).collect();
    for (id, job) in &config.jobs {
        let workflow = job.workflow.as_deref().unwrap_or_default();
        for pattern in job.inputs.iter().filter(|entry| !entry.starts_with('@')) {
            if let Err(error) = crate::pathspec::check_input_pattern(pattern) {
                errors.push(
                    ConfigError::new(ErrorCode::InvalidInput, error.to_string()).at(&[
                        "workflows",
                        workflow,
                        "jobs",
                        id,
                        "inputs",
                    ]),
                );
            }
        }
        for group in job
            .inputs
            .iter()
            .filter_map(|entry| entry.strip_prefix('@'))
        {
            if config.input_groups.contains_key(group) {
                continue;
            }
            let item = format!("@{group}");
            let error = match added_by(&job.template_origins, "inputs", &item) {
                Some(template) => ConfigError::new(
                    ErrorCode::UnknownInputGroup,
                    format!(
                        "template `{template}` (extended by job `{id}`) uses `@{group}`, which isn't defined"
                    ),
                )
                .at(&["templates", template, "inputs"]),
                None => ConfigError::new(
                    ErrorCode::UnknownInputGroup,
                    format!("job `{id}` uses `@{group}`, which isn't defined"),
                )
                .at(&["workflows", workflow, "jobs", id, "inputs"]),
            };
            errors.push(match suggest::closest(group, &groups) {
                Some(close) => error.suggest(format!("did you mean `@{close}`?")),
                None => error.suggest(format!("Define `{group}` under `input_groups`.")),
            });
        }
    }
    errors
}

/// A pass store is an HTTP store (`url`) or a bucket (`s3`), never both; its URL or endpoint may
/// carry the run's token or keys; a workflow uses it (a `skip: planner` GitHub Actions workflow,
/// or any CircleCI config); and on CircleCI it's an HTTP store.
pub(super) fn check_pass_store(config: &CigenConfig, document: &Document) -> Vec<ConfigError> {
    let Some(store) = &config.pass_store else {
        return Vec::new();
    };
    let mut errors = Vec::new();
    match (&store.url, &store.s3) {
        (Some(url), None) => {
            if !crate::store::may_carry_token(url) {
                errors.push(
                    document
                        .error_at(
                            ErrorCode::InsecurePassStore,
                            &["pass_store", "url"],
                            format!(
                                "`{url}` can't carry the run's token: use an HTTPS URL with no user info"
                            ),
                        )
                        .suggest("Give the store's `https://` base URL: jobs send it their OIDC token."),
                );
            }
        }
        (None, Some(s3)) => errors.extend(check_s3(s3, document)),
        _ => errors.push(
            document
                .error_at(
                    ErrorCode::InvalidPassStore,
                    &["pass_store"],
                    "`pass_store` takes one of `url` or `s3`",
                )
                .suggest("Give `url` for an HTTP pass-record store, or `s3` for an S3-compatible bucket, and not both."),
        ),
    }
    let provider = |name: &str| config.providers.iter().any(|provider| provider == name);
    let planned = config
        .workflows
        .values()
        .any(|workflow| workflow.skip_mode() == crate::schema::SkipMode::Planner);
    if !(planned && provider("github")) && !provider("circleci") {
        errors.push(
            document
                .error_at(ErrorCode::UnusedPassStore, &["pass_store"], "no workflow uses the pass store")
                .suggest("CircleCI configs and GitHub Actions workflows with `skip: planner` use `pass_store`: set `skip: planner` on a workflow, or remove `pass_store`."),
        );
    }
    if store.s3.is_some() && provider("circleci") {
        errors.push(
            document
                .error_at(
                    ErrorCode::InvalidPassStore,
                    &["pass_store", "s3"],
                    "an S3 pass store doesn't work on CircleCI yet",
                )
                .suggest("On CircleCI, use an HTTP pass-record store (`pass_store: { url }`). A bucket's write key would be readable by every branch, so S3 needs an AWS role only `main` can assume, which isn't built yet."),
        );
    }
    errors
}

/// A branch name the generated condition can hold as a literal: what git allows in a branch
/// name, without quotes, spaces or glob characters.
fn plain_branch(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.ends_with('/')
        && !name.contains("..")
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
}

fn check_s3(s3: &crate::schema::S3PassStoreConfig, document: &Document) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    let mut invalid = |path: &[&str], message: String, suggestion: &str| {
        let mut full = vec!["pass_store", "s3"];
        full.extend_from_slice(path);
        errors.push(
            document
                .error_at(ErrorCode::InvalidPassStore, &full, message)
                .suggest(suggestion),
        );
    };
    if s3.bucket.is_empty() || s3.bucket.contains('/') {
        invalid(
            &["bucket"],
            format!("`{}` isn't a bucket name", s3.bucket),
            "Give the bucket's name alone: its prefix goes in `prefix`.",
        );
    }
    if s3.region.is_empty() {
        invalid(
            &["region"],
            "`region` is empty".into(),
            "Give the bucket's AWS region, or `auto` for Cloudflare R2.",
        );
    }
    if s3.region == "auto" && s3.endpoint.is_none() {
        invalid(
            &["region"],
            "`region: auto` (Cloudflare R2) needs `endpoint`: without one cigen asks AWS".into(),
            "Give R2's S3 API URL as `endpoint` (`https://<account id>.r2.cloudflarestorage.com`), or an AWS region.",
        );
    }
    if s3.prefix.starts_with('/') {
        invalid(
            &["prefix"],
            format!("the `prefix` `{}` starts with `/`", s3.prefix),
            "Write the prefix without a leading `/`, such as `ci/`.",
        );
    } else if !s3.prefix.is_empty() && !s3.prefix.ends_with('/') {
        invalid(
            &["prefix"],
            format!("the `prefix` `{}` doesn't end with `/`", s3.prefix),
            &format!(
                "Write it as a folder, `{}/`, so passes don't share a name with other objects.",
                s3.prefix
            ),
        );
    }
    match &s3.trusted_branches {
        Some(branches) if branches.is_empty() => invalid(
            &["trusted_branches"],
            "`trusted_branches` is empty, so no run would ever record a pass".into(),
            "Name the branches whose pushes record passes, or leave `trusted_branches` out for the repository's default branch.",
        ),
        Some(branches) => {
            for branch in branches.iter().filter(|branch| !plain_branch(branch)) {
                invalid(
                    &["trusted_branches"],
                    format!("`{branch}` in `trusted_branches` isn't a branch name"),
                    "Name each branch exactly (`main`, `release/2.x`): no patterns, quotes or spaces.",
                );
            }
        }
        None => {}
    }
    // It goes into the gate's `environment.name` expression as a string literal.
    if let Err(error) =
        crate::modules::shell::check_token("write_environment", &s3.write_environment, "")
    {
        invalid(
            &["write_environment"],
            format!("{error}"),
            "Name the GitHub environment holding the write key with letters, digits and `._+-` (`cigen-pass-write` when left out).",
        );
    }
    if let Some(endpoint) = &s3.endpoint
        && !crate::store::may_carry_token(endpoint)
    {
        errors.push(
            document
                .error_at(
                    ErrorCode::InsecurePassStore,
                    &["pass_store", "s3", "endpoint"],
                    format!(
                        "the endpoint `{endpoint}` can't carry the bucket's keys: use an HTTPS URL with no user info"
                    ),
                )
                .suggest("Give the S3 API's `https://` base URL, such as `https://<account>.r2.cloudflarestorage.com`."),
        );
    }
    errors
}

/// Each `unclaimed` entry must be a glob, matched like an input (`crate::pathspec`).
pub(super) fn check_unclaimed(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for pattern in &config.unclaimed {
        let error = if pattern.trim().is_empty() {
            ConfigError::new(ErrorCode::InvalidInput, "an `unclaimed` entry is empty")
                .suggest("Give a glob of tracked files, such as `docs/` or `*.md`, or remove it.")
        } else if let Some(group) = pattern.strip_prefix('@') {
            ConfigError::new(
                ErrorCode::InvalidInput,
                format!("`unclaimed` takes globs, not input groups (`{pattern}`)"),
            )
            .suggest(format!(
                "List the files `{group}` shouldn't claim as globs, such as `docs/`."
            ))
        } else if let Err(error) = crate::pathspec::check_pattern(pattern) {
            ConfigError::new(ErrorCode::InvalidInput, error.to_string())
        } else {
            continue;
        };
        errors.push(error.at(&["unclaimed"]));
    }
    errors
}

/// `trust_branch_passes` (#1075) is CircleCI's alone: GitHub Actions scopes a cache to its
/// branch, so a run on the default branch can't read a pass a branch saved, and a pass store
/// decides for itself which passes a run may reuse. Written in the `github:` block, it's refused
/// rather than ignored.
pub(super) fn check_trust_branch_passes(config: &CigenConfig) -> Vec<ConfigError> {
    let written = |block: &Option<serde_yaml::Mapping>| {
        block
            .as_ref()
            .is_some_and(|block| block.contains_key("trust_branch_passes"))
    };
    if !written(&config.github) {
        return Vec::new();
    }
    vec![ConfigError::new(
        ErrorCode::InvalidInput,
        "`trust_branch_passes` can't work on GitHub Actions: a run on the default branch can't read the cache a branch saved its pass in",
    )
    .suggest("Remove it from the `github:` block. It works on CircleCI, whose cache every branch shares: `circleci: { trust_branch_passes: \"<why>\" }`.")
    .at(&["github", "trust_branch_passes"])]
}

/// `circleci: { setup_options: { on_fail } }` (#1073) runs steps when CircleCI's setup job fails.
/// A project that doesn't generate for CircleCI has no setup job, and GitHub's planner job has no
/// equivalent cigen could map it to, so it's refused rather than ignored.
pub(super) fn check_setup_on_fail(config: &CigenConfig) -> Vec<ConfigError> {
    if config
        .providers
        .iter()
        .any(|provider| provider == "circleci")
    {
        return Vec::new();
    }
    let written = (config.circleci.as_ref())
        .and_then(|block| block.get("setup_options"))
        .and_then(serde_yaml::Value::as_mapping)
        .is_some_and(|options| options.contains_key("on_fail"));
    if !written {
        return Vec::new();
    }
    vec![ConfigError::new(
        ErrorCode::InvalidInput,
        "`circleci: { setup_options: { on_fail } }` runs steps when CircleCI's setup job fails, and this project doesn't generate for CircleCI",
    )
    .suggest("Remove it, or add `circleci` to `provider`. On GitHub, a job with `if: failure()` that `needs` the jobs you watch reports a failed run.")
    .at(&["circleci", "setup_options", "on_fail"])]
}

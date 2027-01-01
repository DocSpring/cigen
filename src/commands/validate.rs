//! `cigen validate`: load the config and report every problem in it.

use super::project::{CONFIG_OUTSIDE, hash_config, locate};
use super::report::{OutputFormat, print_json};
use anyhow::Result;
use cigen::config::{ConfigErrors, load_for};
use cigen::planning::warnings::nothing_planned;
use clap::Args;
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Debug, Args)]
pub struct ValidateArgs {
    /// The config: a cigen.yml file or a .cigen/ directory (found in --base-dir by default)
    #[arg(short, long)]
    pub config: Option<PathBuf>,

    /// The project root, where input patterns, step paths and module files are looked up
    /// (default: the folder that holds the config, as for generate)
    #[arg(long = "base-dir")]
    pub base_dir: Option<PathBuf>,

    /// Output format
    #[arg(long, value_enum, default_value_t = OutputFormat::Text)]
    pub format: OutputFormat,

    /// Fail when there's a warning, too: a misspelled input path, say (not a glob that matches nothing yet)
    #[arg(long)]
    pub strict: bool,
}

#[derive(Serialize)]
struct Report<'a> {
    valid: bool,
    config: Option<&'a Path>,
    errors: &'a ConfigErrors,
    /// Problems that don't stop it generating (`cigen generate` prints them too).
    warnings: &'a [cigen::report::Warning],
}

/// Returns whether the config is valid. Errors in text form go to stderr through the caller,
/// like every other command's config errors; JSON goes to stdout either way.
pub fn validate_command(args: ValidateArgs) -> Result<bool> {
    // validate writes nothing, so git's listings and what the steps' files say are read once
    // for every job (as `cigen hash` does), not once per job.
    let _snapshot = cigen::pathspec::Snapshot::begin();
    // Its warnings list every job that never skips, with why: converting says it no more.
    cigen::report::list_never_skips();
    // validate predicts generate, so it checks the config against the project generate writes
    // for, and `--base-dir` overrides it the same way (`super::project`).
    let located = locate(args.config.as_deref(), args.base_dir.as_deref());
    let base_dir = args.base_dir.as_deref();
    let (path, config_path, root) = match &located {
        Ok(found) => (
            Ok(found.shown.clone()),
            Some(found.config.clone()),
            found.root.clone(),
        ),
        Err(error) => (
            Err(ConfigErrors::from(error.clone())),
            None,
            PathBuf::from("."),
        ),
    };
    let root = root.as_path();
    let result = path
        .as_ref()
        .map_err(Clone::clone)
        .and_then(|path| {
            let config = config_path.as_deref().unwrap_or(path);
            cigen::timings::time("load", || load_for(config, root)).map(|config| (path, config))
        })
        .and_then(|(path, config)| {
            let refused = cigen::timings::time("check_providers", || {
                cigen::orchestrator::after_checks::check_providers(&config, root)
            });
            if refused.is_empty() {
                Ok((path, config))
            } else {
                let file = config_path.as_deref().unwrap_or(path);
                Err(cigen::config::located(file, ConfigErrors(refused)))
            }
        })
        .and_then(|(path, config)| {
            // How generate would name the config to CI, refusing what generate refuses.
            let located = located
                .as_ref()
                .map_err(|error| ConfigErrors::from(error.clone()))?;
            let hash = cigen::timings::time("hash_config", || hash_config(located))
                .map_err(ConfigErrors::from)?;
            Ok((path, config, hash))
        });
    let warnings =
        match &result {
            Ok((_, config, hash)) => {
                let outside = hash.warning.iter().map(|message| cigen::report::Warning {
                    code: CONFIG_OUTSIDE.to_string(),
                    message: message.clone(),
                });
                cigen::timings::time("nothing_planned", || {
                    nothing_planned(config, &hash.file, root)
                })?
                .into_iter()
                .map(|message| cigen::report::Warning {
                    code: cigen::planning::warnings::CODE.to_string(),
                    message,
                })
                .chain(
                    cigen::timings::time("planning::warnings::mixed_os_matrices", || {
                        cigen::planning::warnings::mixed_os_matrices(config, &hash.file, root)
                    })?
                    .into_iter()
                    .map(|message| cigen::report::Warning {
                        code: cigen::planning::warnings::MIXED_OS_CODE.to_string(),
                        message,
                    }),
                )
                .chain(
                    cigen::timings::time("planning::forced_needs::warnings", || {
                        cigen::planning::forced_needs::warnings(config, &hash.file, root)
                    })?
                    .into_iter()
                    .map(|message| cigen::report::Warning {
                        code: cigen::planning::forced_needs::CODE.to_string(),
                        message,
                    }),
                )
                .chain(
                    cigen::config::triggers::gate_warnings(config)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::triggers::WARNING_CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::timings::time("hashing::excludes::warnings", || {
                        cigen::hashing::excludes::warnings(config, root)
                    })?
                    .into_iter()
                    .map(|message| cigen::report::Warning {
                        code: cigen::hashing::excludes::CODE.to_string(),
                        message,
                    }),
                )
                .chain(
                    cigen::timings::time("hashing::every_file::warnings", || {
                        cigen::hashing::every_file::warnings(config, root)
                    })
                    .into_iter()
                    .map(|message| cigen::report::Warning {
                        code: cigen::hashing::every_file::CODE.to_string(),
                        message,
                    }),
                )
                .chain(
                    cigen::timings::time("skip_flow::without_inputs::warnings", || {
                        cigen::skip_flow::without_inputs::warnings(config)
                    })
                    .into_iter()
                    .map(|message| cigen::report::Warning {
                        code: cigen::skip_flow::without_inputs::CODE.to_string(),
                        message,
                    }),
                )
                .chain(
                    cigen::timings::time("hashing::never_skips::warnings", || {
                        cigen::hashing::never_skips::warnings(config, root)
                    })
                    .into_iter()
                    .map(|message| cigen::report::Warning {
                        code: cigen::hashing::never_skips::CODE.to_string(),
                        message,
                    }),
                )
                .chain((config.input_warnings.iter()).map(|(code, message)| {
                    cigen::report::Warning {
                        code: code.to_string(),
                        message: message.clone(),
                    }
                }))
                .chain(
                    cigen::timings::time("modules::lockfile_note::warnings", || {
                        cigen::modules::lockfile_note::warnings(config, root)
                    })
                    .into_iter()
                    .map(|message| cigen::report::Warning {
                        code: cigen::modules::lockfile_note::CODE.to_string(),
                        message,
                    }),
                )
                .chain(
                    cigen::config::triggers::circleci_warnings(config)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::triggers::BASES_WARNING_CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::config::flags::warnings(config)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::flags::WARNING_CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::config::circleci_halt::warnings(config)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::circleci_halt::CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::timings::time("config::docker_restart::warnings", || {
                        cigen::config::docker_restart::warnings(config, root)
                    })
                    .into_iter()
                    .map(|message| cigen::report::Warning {
                        code: cigen::config::docker_restart::CODE.to_string(),
                        message,
                    }),
                )
                .chain(unmatched_inputs(config, root))
                .chain(cigen::config::after_all::warnings(config).into_iter().map(
                    |(code, message)| cigen::report::Warning {
                        code: code.to_string(),
                        message,
                    },
                ))
                .chain(
                    cigen::config::built_images::warnings(config)
                        .into_iter()
                        .map(|(code, message)| cigen::report::Warning {
                            code: code.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::timings::time("inputs::unlisted_releases", || {
                        cigen::inputs::unlisted_releases(config)
                    })
                    .into_iter()
                    .map(|message| cigen::report::Warning {
                        code: cigen::inputs::UNLISTED_RELEASE_CODE.to_string(),
                        message,
                    }),
                )
                .chain(
                    cigen::config::default_branch::warnings(config, root)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::default_branch::CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::config::command_inputs::env::warnings(config)
                        .into_iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::command_inputs::env::CODE.to_string(),
                            message,
                        }),
                )
                .chain(
                    cigen::timings::time("config::template_excludes::warnings", || {
                        cigen::config::template_excludes::warnings(config, root)
                    })
                    .into_iter()
                    .map(|message| cigen::report::Warning {
                        code: cigen::config::template_excludes::CODE.to_string(),
                        message,
                    }),
                )
                .chain(
                    config
                        .unused_templates
                        .iter()
                        .map(|message| cigen::report::Warning {
                            code: cigen::config::templates::UNUSED_WARNING_CODE.to_string(),
                            message: message.clone(),
                        }),
                )
                .chain(outside)
                .collect::<Vec<_>>()
            }
            Err(_) => Vec::new(),
        };
    let mut warnings = warnings;
    if base_dir.is_none()
        && let Some(config) = &config_path
        && let Some(hint) = base_dir_hint(config, root, &warnings)
    {
        warnings.push(hint);
    }
    let result = result.map(|(_, config, _)| (config.jobs.len(), config.workflows.len()));
    // `--strict` fails a config that loads but has a warning, other than a step the config set
    // aside on purpose (`strict_inputs: false`: it's there to be read, not fixed), a glob that
    // matches nothing yet, which may be meant for files added later (#519), or an upload-artifact
    // commit cigen doesn't list yet, which updating cigen fixes.
    let failing = warnings
        .iter()
        .filter(|warning| warning.code != cigen::inputs::trust::report::SET_ASIDE)
        .filter(|warning| warning.code != cigen::config::unmatched_inputs::GLOB_CODE)
        .filter(|warning| warning.code != cigen::inputs::UNLISTED_RELEASE_CODE)
        .count();
    let strict_failure = args.strict && result.is_ok() && failing > 0;
    match args.format {
        OutputFormat::Json => {
            let none = ConfigErrors(Vec::new());
            print_json(&Report {
                valid: result.is_ok() && !strict_failure,
                config: path.as_deref().ok(),
                errors: result.as_ref().err().unwrap_or(&none),
                warnings: &warnings,
            })?;
            Ok(result.is_ok() && !strict_failure)
        }
        OutputFormat::Text => {
            let (jobs, workflows) = result?;
            let path = path.expect("the config loaded, so it was found");
            if !strict_failure {
                println!(
                    "{} is valid: {jobs} job(s) in {workflows} workflow(s).",
                    path.display()
                );
            }
            for warning in &warnings {
                eprintln!("warning: {}", warning.message);
            }
            if strict_failure {
                eprintln!(
                    "error: {failing} warning(s), and --strict fails on any warning but a step set aside"
                );
            }
            Ok(!strict_failure)
        }
    }
}

/// The hint for a config kept outside the current directory whose excludes, looked up in its
/// own folder, remove nothing: it may describe the repository here (#379), which `--base-dir .`
/// names.
fn base_dir_hint(
    config: &Path,
    root: &Path,
    warnings: &[cigen::report::Warning],
) -> Option<cigen::report::Warning> {
    let excludes = warnings
        .iter()
        .any(|warning| warning.code == cigen::hashing::excludes::CODE);
    let here = std::env::current_dir().ok()?;
    let project = std::fs::canonicalize(root).ok()?;
    (excludes && !project.starts_with(&here)).then(|| cigen::report::Warning {
        code: BASE_DIR_HINT.to_string(),
        message: format!(
            "the config is outside the current directory, so its files were looked up in `{}`, \
             the folder that holds it, where `generate` would write; if it describes the \
             repository here, run `cigen validate --config {} --base-dir .`",
            root.display(),
            config.display()
        ),
    })
}

/// The hint's code, stable for `--format json`.
const BASE_DIR_HINT: &str = "validate_base_dir";

/// The includes that match nothing: warnings, then the notes about globs that match nothing yet.
fn unmatched_inputs(
    config: &cigen::schema::CigenConfig,
    root: &Path,
) -> Vec<cigen::report::Warning> {
    use cigen::config::unmatched_inputs::{CODE, GLOB_CODE, check};
    let found = check(config, root);
    let warnings = found.warnings.into_iter().map(|message| (CODE, message));
    let notes = found.notes.into_iter().map(|message| (GLOB_CODE, message));
    warnings
        .chain(notes)
        .map(|(code, message)| cigen::report::Warning {
            code: code.to_string(),
            message,
        })
        .collect()
}

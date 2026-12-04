//! Which toolchain families' files a job gets, and why. Every job gets every family unless it
//! sets `narrow_inputs: true`; a module always adds its own. A narrowed job gets the families
//! of its modules and of the commands it visibly runs, and every family when it runs anything
//! cigen can't see into.
use super::families::FAMILIES;
use super::shell::{Reader, Seen, StepDir, is_shell};
use crate::schema::{CigenConfig, Job, RunCommand, Step};
use anyhow::Result;
use serde_yaml::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

mod actions;
mod defaults;

use actions::read_action;

/// Which families a job gets, and the files cigen read to decide.
#[derive(Debug, Default, PartialEq)]
pub struct Choices {
    pub families: Vec<FamilyChoice>,
    /// Scripts and `package.json` files read for a narrowed job, relative to the project root.
    pub files_read: BTreeSet<String>,
    /// Each family a narrowed job runs and the directories it runs in, relative to the root.
    pub family_dirs: BTreeSet<(&'static str, String)>,
}

/// Whether a job gets a family's files, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct FamilyChoice {
    pub family: &'static str,
    pub included: bool,
    pub reason: String,
}

/// CircleCI steps that read no toolchain's files.
const NEUTRAL_CIRCLECI_STEPS: &[&str] = &[
    "add_ssh_keys",
    "attach_workspace",
    "checkout",
    "persist_to_workspace",
    "restore_cache",
    "save_cache",
    "setup_remote_docker",
    "store_artifacts",
    "store_test_results",
];

pub fn choose(
    config: &CigenConfig,
    job: &Job,
    commands: &BTreeSet<String>,
    root: &Path,
    narrow: bool,
) -> Result<Choices> {
    let mut from_modules: BTreeMap<&str, String> = BTreeMap::new();
    for module in &job.modules {
        let spec = crate::modules::spec(&module.name)?;
        from_modules
            .entry(spec.family)
            .or_insert_with(|| format!("module `{}`", module.name));
    }
    let mut files_read = BTreeSet::new();
    let mut family_dirs = BTreeSet::new();
    let seen = if narrow {
        let mut reader = Reader::new(root);
        let defaults = defaults::for_job(config, job);
        if let Some(shell) = defaults.shell.iter().find(|shell| !is_shell(shell)) {
            reader.opaque(format!("steps in `shell: {shell}`"));
        }
        if let Some(why) = &defaults.unreadable_runner {
            reader.opaque(why.clone());
        }
        let context = Context {
            commands,
            root,
            dir: defaults
                .dir
                .as_deref()
                .map_or(StepDir::Root, StepDir::Named),
        };
        read_steps(&mut reader, &job.steps, "a step", &context);
        for name in commands {
            let origin = format!("command `{name}`");
            read_steps(&mut reader, &config.commands[name].steps, &origin, &context);
        }
        if reader
            .seen
            .iter()
            .any(|seen| matches!(seen, Seen::Family("node", _)))
        {
            read_package_scripts(&mut reader, root)?;
        }
        files_read = reader.files_read().clone();
        family_dirs = std::mem::take(&mut reader.dirs);
        reader.seen
    } else {
        Vec::new()
    };
    let opaque = seen.iter().find_map(|seen| match seen {
        Seen::Opaque(why) => Some(why.clone()),
        Seen::Family(..) => None,
    });
    let families = FAMILIES
        .iter()
        .map(|family| {
            let name = family.name;
            let used = seen.iter().find_map(|seen| match seen {
                Seen::Family(found, where_) if *found == name => Some(where_.clone()),
                _ => None,
            });
            let (included, reason) = if let Some(module) = from_modules.get(name) {
                (true, module.clone())
            } else if !narrow {
                (
                    true,
                    "every job gets every toolchain's files unless it sets `narrow_inputs: true`"
                        .to_string(),
                )
            } else if let Some(where_) = used {
                (true, format!("it runs {where_}"))
            } else if let Some(why) = &opaque {
                (true, format!("it runs {why}"))
            } else {
                (false, "narrowed: nothing the job runs uses it".to_string())
            };
            FamilyChoice {
                family: name,
                included,
                reason,
            }
        })
        .collect();
    Ok(Choices {
        families,
        files_read,
        family_dirs,
    })
}

/// What every step of a job shares.
struct Context<'a> {
    commands: &'a BTreeSet<String>,
    root: &'a Path,
    /// The job's default working directory (GitHub's `defaults.run.working-directory`).
    dir: StepDir<'a>,
}

fn read_steps(reader: &mut Reader, steps: &[Step], origin: &str, context: &Context) {
    for step in steps {
        match step {
            Step::Run(run) => {
                let mut keys = run.extra.clone();
                if let RunCommand::Options(options) = &run.run {
                    keys.extend(options.extra.clone());
                }
                read_run(reader, run.run.command(), origin, &keys, context.dir);
            }
            Step::Uses(uses) => read_action(reader, &uses.uses, context.root, &mut BTreeSet::new()),
            Step::RestoreCache { .. } | Step::SaveCache { .. } => {}
            Step::Custom(value) => read_custom(reader, value, origin, context.commands),
        }
    }
}

/// A run step: its `shell:` must be a POSIX shell for cigen to read it, and it runs in its own
/// working directory, or the job's.
pub(super) fn read_run(
    reader: &mut Reader,
    command: &str,
    origin: &str,
    keys: &BTreeMap<String, Value>,
    default_dir: StepDir,
) {
    if let Some(shell) = keys.get("shell") {
        match shell.as_str() {
            Some(shell) if is_shell(shell) => {}
            _ => return reader.opaque(format!("a step in {origin} with `shell: {}`", yaml(shell))),
        }
    }
    let dir = ["working-directory", "working_directory"]
        .iter()
        .find_map(|key| keys.get(*key));
    match dir {
        None => reader.step(command, origin, default_dir),
        Some(Value::String(dir)) => reader.step(command, origin, StepDir::Named(dir)),
        Some(other) => reader.opaque(format!(
            "a step in {origin} with `working-directory: {}`",
            yaml(other)
        )),
    }
}

fn yaml(value: &Value) -> String {
    serde_yaml::to_string(value)
        .unwrap_or_default()
        .trim()
        .to_string()
}

/// A step only one provider understands, or a command used by name.
fn read_custom(reader: &mut Reader, value: &Value, origin: &str, commands: &BTreeSet<String>) {
    let name = match value {
        Value::String(name) => Some(name.as_str()),
        Value::Mapping(map) if map.len() == 1 => map.keys().next().and_then(Value::as_str),
        _ => None,
    };
    if let Some(name) = name
        && (commands.contains(name) || NEUTRAL_CIRCLECI_STEPS.contains(&name))
    {
        return; // a used command's steps are read on their own
    }
    if let (Some(Value::String(run)), Value::Mapping(map)) = (value.get("run"), value) {
        let keys = map
            .iter()
            .filter_map(|(key, value)| Some((key.as_str()?.to_string(), value.clone())))
            .collect();
        return read_run(reader, run, origin, &keys, StepDir::Root);
    }
    reader.opaque(format!("a step cigen doesn't know in {origin}"));
}

/// `pnpm build` runs whatever the `build` script says, in whichever package it runs in, so a
/// job that runs a Node package manager also runs every script of every `package.json` in the
/// project, each in its own directory.
fn read_package_scripts(reader: &mut Reader, root: &Path) -> Result<()> {
    let walk = walkdir::WalkDir::new(root)
        .sort_by_file_name()
        .into_iter()
        .filter_entry(|entry| {
            let name = entry.file_name().to_string_lossy();
            entry.depth() == 0 || !(name == "node_modules" || name.starts_with('.'))
        });
    for entry in walk {
        let entry = entry?;
        if !entry.file_type().is_file() || entry.file_name() != "package.json" {
            continue;
        }
        let relative = entry
            .path()
            .strip_prefix(root)?
            .to_string_lossy()
            .replace('\\', "/");
        reader.mark_read(&relative);
        let dir = relative
            .strip_suffix("package.json")
            .unwrap_or("")
            .trim_end_matches('/');
        let scripts = std::fs::read_to_string(entry.path())
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .and_then(|json| json.get("scripts").cloned());
        let Some(serde_json::Value::Object(scripts)) = scripts else {
            continue;
        };
        for (name, script) in scripts {
            let origin = format!("the `{name}` script in `{relative}`");
            match script.as_str() {
                Some(text) => reader.step(text, &origin, StepDir::Named(dir)),
                None => reader.opaque(origin),
            }
        }
    }
    Ok(())
}

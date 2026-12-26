//! Placements on CircleCI (#863): the setup job runs the project's command to choose each job's
//! form (`--circleci-place`), hashes each placed job as its form (`--hash-dir`), and continues
//! with each placed job's form in its place (`--circleci-continue`). The three read one file of
//! choices, so a job hashes as the form that runs.
//!
//! Choosing never fails the pipeline: a command that fails, hangs or prints a line naming no form
//! leaves the jobs it would have placed in their default forms, with a warning.

use anyhow::{Context, Result, bail};
use cigen::skip_flow::CIRCLECI_RECORDER_PREFIX;
use serde_yaml::{Mapping, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long the command may run before the setup job gives up on it.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(300);

/// The variable a `when_placed` job gets: the jobs placed under its placements, sorted.
pub const PLACED_JOBS_VAR: &str = "CIGEN_PLACED_JOBS";

/// A job's form under a placement, as the setup job's `--form` gives it:
/// `<job>=<placement>[@<definition digest>]:<requires>`, the requires comma-separated.
#[derive(Debug, Clone, PartialEq)]
pub struct Form {
    pub job: String,
    pub placement: String,
    pub digest: Option<String>,
    pub requires: Vec<String>,
}

/// Parses each `--form`. Job and placement names hold no `=`, `@`, `:` or `,`.
pub fn parse_forms(args: &[String]) -> Result<Vec<Form>> {
    args.iter()
        .map(|arg| {
            let error =
                || format!("`--form {arg}` must be `<job>=<placement>[@<digest>]:<requires>`");
            let (job, rest) = arg.split_once('=').with_context(error)?;
            let (form, requires) = rest.split_once(':').with_context(error)?;
            let (placement, digest) = match form.split_once('@') {
                Some((placement, digest)) => (placement, Some(digest.to_string())),
                None => (form, None),
            };
            if job.is_empty() || placement.is_empty() {
                bail!(error());
            }
            Ok(Form {
                job: job.to_string(),
                placement: placement.to_string(),
                digest,
                requires: (requires.split(','))
                    .filter(|need| !need.is_empty())
                    .map(str::to_string)
                    .collect(),
            })
        })
        .collect()
}

/// Each `--when-placed <job>=<placement>,...`: the jobs that run only when some job was placed
/// under one of their placements.
pub fn parse_when_placed(args: &[String]) -> Result<BTreeMap<String, BTreeSet<String>>> {
    args.iter()
        .map(|arg| {
            let (job, placements) = arg.split_once('=').with_context(|| {
                format!("`--when-placed {arg}` must be `<job>=<placement>,...`")
            })?;
            let placements = (placements.split(','))
                .filter(|name| !name.is_empty())
                .map(str::to_string)
                .collect();
            Ok((job.to_string(), placements))
        })
        .collect()
}

/// The choices in `printed`, one `<job>=<placement>` a line, by job: only those naming one of
/// `forms`. Every other line is a warning, and a job placed twice stays in its default form.
pub fn choices(printed: &str, forms: &[Form]) -> BTreeMap<String, String> {
    let mut chosen: BTreeMap<String, String> = BTreeMap::new();
    let mut twice = BTreeSet::new();
    for line in printed.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((job, placement)) = line.split_once('=') else {
            eprintln!("warning: placements: `{line}` isn't `<job>=<placement>`, so it's ignored");
            continue;
        };
        let (job, placement) = (job.trim(), placement.trim());
        if !forms
            .iter()
            .any(|form| form.job == job && form.placement == placement)
        {
            eprintln!(
                "warning: placements: job `{job}` has no form under `{placement}`, so it runs in its default form"
            );
            continue;
        }
        if chosen.get(job).is_some_and(|earlier| earlier != placement) {
            twice.insert(job.to_string());
        }
        chosen.insert(job.to_string(), placement.to_string());
    }
    for job in twice {
        eprintln!(
            "warning: placements: job `{job}` was placed under two placements, so it runs in its default form"
        );
        chosen.remove(&job);
    }
    chosen
}

/// Runs `command` and writes the choices it printed to `output`, one `<job>=<placement>` a line.
/// A command that fails or runs too long places nothing.
pub fn choose(command: &str, forms: &[Form], output: &Path) -> Result<()> {
    let chosen = match run(command) {
        Ok(printed) => choices(&printed, forms),
        Err(error) if couldnt_run(&error).is_some() => {
            let code = couldnt_run(&error).unwrap_or_default();
            eprintln!(
                "error: placements: the command `{command}` couldn't run (exit {code}): check the \
                 setup image has its interpreter (`setup_options.image`)"
            );
            std::process::exit(cigen::config::placements::COULDNT_RUN_EXIT);
        }
        Err(error) => {
            eprintln!(
                "warning: placements: the command failed, so every job runs in its default form: {error:#}"
            );
            BTreeMap::new()
        }
    };
    for (job, placement) in &chosen {
        println!("{job} runs under {placement}");
    }
    if chosen.is_empty() {
        println!("Every job runs in its default form");
    }
    write(&chosen, output)
}

fn write(chosen: &BTreeMap<String, String>, output: &Path) -> Result<()> {
    let text: String = (chosen.iter())
        .map(|(job, placement)| format!("{job}={placement}\n"))
        .collect();
    if let Some(dir) = output.parent().filter(|dir| !dir.as_os_str().is_empty()) {
        std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    std::fs::write(output, text).with_context(|| format!("writing {}", output.display()))
}

/// What `command` printed, run with `sh -c`; an error if it fails or outlasts the timeout.
fn run(command: &str) -> Result<String> {
    let mut child = std::process::Command::new("sh")
        .args(["-c", command])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .with_context(|| format!("running `{command}`"))?;
    let mut stdout = child.stdout.take().expect("piped stdout");
    let reader = std::thread::spawn(move || {
        let mut printed = String::new();
        stdout.read_to_string(&mut printed).map(|_| printed)
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break status;
        }
        if started.elapsed() > COMMAND_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            bail!(
                "`{command}` ran for more than {} seconds",
                COMMAND_TIMEOUT.as_secs()
            );
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let printed = reader
        .join()
        .map_err(|_| anyhow::anyhow!("reading `{command}`'s output"))?
        .with_context(|| format!("reading `{command}`'s output"))?;
    if let Some(code @ (126 | 127)) = status.code() {
        return Err(CouldntRun(code).into());
    }
    if !status.success() {
        bail!("`{command}` exited with {status}");
    }
    Ok(printed)
}

/// The shell's status for a command it couldn't run: 126 (not executable) or 127 (not found).
#[derive(Debug)]
struct CouldntRun(i32);

impl std::fmt::Display for CouldntRun {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "couldn't run (exit {})", self.0)
    }
}

impl std::error::Error for CouldntRun {}

/// The status, when `error` is a command the shell couldn't run.
fn couldnt_run(error: &anyhow::Error) -> Option<i32> {
    error
        .downcast_ref::<CouldntRun>()
        .map(|CouldntRun(code)| *code)
}

/// The choices the place step wrote to `path`, checked against `forms` again. A missing file
/// places nothing.
pub fn read(path: &Path, forms: &[Form]) -> BTreeMap<String, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => choices(&text, forms),
        Err(error) => {
            eprintln!(
                "warning: placements: can't read {}, so every job runs in its default form: {error}",
                path.display()
            );
            BTreeMap::new()
        }
    }
}

/// `root` with each chosen job's form in its place: the form's definition under the job's name,
/// the job's entries requiring the form's requires, the job's recorder gone (a form records its
/// own pass), and each gate waiting for one marker from it.
pub fn apply(root: &mut Value, chosen: &BTreeMap<String, String>, forms: &[Form]) -> Result<()> {
    for (job, placement) in chosen {
        let form = (forms.iter())
            .find(|form| &form.job == job && &form.placement == placement)
            .expect("a chosen form is one of the forms");
        let jobs = (root.get_mut("jobs").and_then(Value::as_mapping_mut))
            .context("the config has no `jobs`")?;
        let form_id = cigen::config::placements::form_id(job, placement);
        let Some(definition) = jobs.get(form_id.as_str()).cloned() else {
            bail!("the config has no job `{form_id}`, job `{job}`'s form under `{placement}`");
        };
        if !jobs.contains_key(job.as_str()) {
            bail!("the config has no job `{job}` to place");
        }
        jobs.insert(job.as_str().into(), definition);
        let recorder = format!("{CIRCLECI_RECORDER_PREFIX}{job}");
        jobs.remove(recorder.as_str());
        for_each_entry(root, |entries| {
            entries.retain(|entry| entry_name(entry) != Some(recorder.as_str()));
            for entry in entries.iter_mut() {
                if entry_name(entry) == Some(job.as_str()) {
                    set_requires(entry, &form.requires);
                } else {
                    drop_requirement(entry, &recorder);
                }
            }
        });
        for gate in super::gates(root) {
            let Some(env) = (root.get_mut("jobs"))
                .and_then(|jobs| jobs.get_mut(gate.as_str()))
                .and_then(|gate| gate.get_mut("environment"))
                .and_then(Value::as_mapping_mut)
            else {
                continue;
            };
            if let Some(Value::String(checked)) = env.get_mut(super::GATE_JOBS) {
                *checked = (checked.split_whitespace())
                    .map(|entry| match entry.split_once(':') {
                        Some((name, _)) if name == job => name,
                        _ => entry,
                    })
                    .collect::<Vec<_>>()
                    .join(" ");
            }
        }
    }
    Ok(())
}

/// The `when_placed` jobs no chosen placement switches on, which the plan leaves out. Each one
/// that stays gets the jobs placed under its placements in `CIGEN_PLACED_JOBS`.
pub fn when_placed(
    root: &mut Value,
    waiting: &BTreeMap<String, BTreeSet<String>>,
    chosen: &BTreeMap<String, String>,
) -> BTreeSet<String> {
    let mut left_out = BTreeSet::new();
    for (job, placements) in waiting {
        // In its `forced` form (#964), which runs in the job's place in a forced pipeline.
        if chosen.contains_key(job) {
            continue;
        }
        let placed: Vec<&str> = (chosen.iter())
            .filter(|(_, placement)| placements.contains(*placement))
            .map(|(placed, _)| placed.as_str())
            .collect();
        if placed.is_empty() {
            left_out.insert(job.clone());
            continue;
        }
        let Some(definition) = (root.get_mut("jobs"))
            .and_then(|jobs| jobs.get_mut(job.as_str()))
            .and_then(Value::as_mapping_mut)
        else {
            continue;
        };
        let env = definition
            .entry("environment".into())
            .or_insert_with(|| Value::Mapping(Mapping::new()));
        if let Some(env) = env.as_mapping_mut() {
            env.insert(PLACED_JOBS_VAR.into(), placed.join(" ").into());
        }
    }
    left_out
}

fn for_each_entry(root: &mut Value, mut each: impl FnMut(&mut Vec<Value>)) {
    let Some(workflows) = root.get_mut("workflows").and_then(Value::as_mapping_mut) else {
        return;
    };
    for workflow in workflows.values_mut() {
        if let Some(entries) = workflow.get_mut("jobs").and_then(Value::as_sequence_mut) {
            each(entries);
        }
    }
}

/// A workflow entry's job: `- test` or `- test: {...}`.
fn entry_name(entry: &Value) -> Option<&str> {
    match entry {
        Value::String(name) => Some(name),
        Value::Mapping(map) if map.len() == 1 => map.keys().next()?.as_str(),
        _ => None,
    }
}

fn set_requires(entry: &mut Value, requires: &[String]) {
    let name = entry_name(entry).expect("an entry with a name").to_string();
    let mut settings = match entry {
        Value::Mapping(map) => map
            .values()
            .next()
            .and_then(Value::as_mapping)
            .cloned()
            .unwrap_or_default(),
        _ => Mapping::new(),
    };
    settings.remove("requires");
    if !requires.is_empty() {
        let requires = requires.iter().map(|need| need.as_str().into()).collect();
        settings.insert("requires".into(), Value::Sequence(requires));
    }
    *entry = if settings.is_empty() {
        Value::String(name)
    } else {
        let mut wrapper = Mapping::new();
        wrapper.insert(name.into(), Value::Mapping(settings));
        Value::Mapping(wrapper)
    };
}

fn drop_requirement(entry: &mut Value, name: &str) {
    let Some(requires) = (entry.as_mapping_mut())
        .and_then(|map| map.values_mut().next())
        .and_then(|settings| settings.get_mut("requires"))
        .and_then(Value::as_sequence_mut)
    else {
        return;
    };
    requires.retain(|need| {
        let required = match need {
            Value::String(need) => Some(need.as_str()),
            Value::Mapping(map) => map.keys().next().and_then(Value::as_str),
            _ => None,
        };
        required != Some(name)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn forms() -> Vec<Form> {
        parse_forms(&["test=home@ab12:compile".into(), "lint=home:".into()]).unwrap()
    }

    #[test]
    fn a_form_parses() {
        assert_eq!(
            forms(),
            vec![
                Form {
                    job: "test".into(),
                    placement: "home".into(),
                    digest: Some("ab12".into()),
                    requires: vec!["compile".into()],
                },
                Form {
                    job: "lint".into(),
                    placement: "home".into(),
                    digest: None,
                    requires: vec![],
                },
            ]
        );
        assert!(parse_forms(&["test=home".into()]).is_err());
    }

    #[test]
    fn only_lines_naming_a_form_count() {
        let chosen = choices(
            "test=home\n# a comment\n\nlint=away\nnonsense\nbuild=home\n",
            &forms(),
        );
        assert_eq!(chosen, BTreeMap::from([("test".into(), "home".into())]));
    }

    #[test]
    fn a_job_placed_twice_stays_in_its_default_form() {
        let mut forms = forms();
        forms.push(parse_forms(&["test=away:".into()]).unwrap().remove(0));
        let chosen = choices("test=home\ntest=away\nlint=home\n", &forms);
        assert_eq!(chosen, BTreeMap::from([("lint".into(), "home".into())]));
    }

    /// The form's definition under the job's name, its requires on the entry, no recorder, and
    /// one gate marker.
    #[test]
    fn a_placed_job_continues_as_its_form() {
        let mut root: Value = serde_yaml::from_str(
            "jobs:
  compile: { steps: [compile] }
  test: { parallelism: 2, steps: [cloud] }
  test__home: { steps: [home] }
  cigen_record_test: { environment: { CIGEN_RECORDS: test }, steps: [record] }
  report: { steps: [report] }
  cigen_gate: { environment: { CIGEN_GATE_JOBS: 'compile test:2' }, steps: [gate] }
workflows:
  ci:
    jobs:
      - compile
      - test: { requires: [compile], context: secrets }
      - cigen_record_test: { requires: [test] }
      - report: { requires: [test, cigen_record_test] }
      - cigen_gate: { requires: [{ compile: terminal }, { test: terminal }] }
",
        )
        .unwrap();
        let chosen = BTreeMap::from([("test".to_string(), "home".to_string())]);
        apply(&mut root, &chosen, &forms()).unwrap();
        let expected: Value = serde_yaml::from_str(
            "jobs:
  compile: { steps: [compile] }
  test: { steps: [home] }
  test__home: { steps: [home] }
  report: { steps: [report] }
  cigen_gate: { environment: { CIGEN_GATE_JOBS: 'compile test' }, steps: [gate] }
workflows:
  ci:
    jobs:
      - compile
      - test: { context: secrets, requires: [compile] }
      - report: { requires: [test] }
      - cigen_gate: { requires: [{ compile: terminal }, { test: terminal }] }
",
        )
        .unwrap();
        assert_eq!(root, expected);

        // A form that requires nothing: the entry holds the rest of its settings.
        let forms = parse_forms(&["test=home:".into()]).unwrap();
        apply(&mut root, &chosen, &forms).unwrap();
        let entry: Value = serde_yaml::from_str("test: { context: secrets }").unwrap();
        assert_eq!(root["workflows"]["ci"]["jobs"][1], entry);
    }

    #[test]
    fn a_failing_command_places_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("placed");
        choose("echo test=home; exit 3", &forms(), &output).unwrap();
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "");
        choose("echo test=home", &forms(), &output).unwrap();
        assert_eq!(std::fs::read_to_string(&output).unwrap(), "test=home\n");
    }
}

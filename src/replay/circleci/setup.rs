//! The setup job's own command lines, read out of a rendered setup config, so replay runs exactly
//! what a pipeline would: the `cigen plan --hash-dir` line of "Hash jobs", with the pipeline
//! values it binds, and the two `cigen plan --circleci-continue` lines of "Plan jobs" a push
//! takes (the usual one, and the one a commit flag with `effect: rerun` takes). The flags a
//! pipeline parameter sets come from "Read commit flags".

use regex::Regex;
use serde_yaml::Value;
use std::collections::BTreeMap;
use std::sync::LazyLock;

/// The lines a push's setup job runs, as rendered.
#[derive(Debug, Clone)]
pub(crate) struct SetupLines {
    /// `cigen plan --hash-dir "$dir" --job ...`
    pub hash: String,
    /// `pvN` → the pipeline value it holds (`pipeline.git.branch`)
    pub pipeline_values: BTreeMap<String, String>,
    /// `cigen plan --circleci-continue "$main" --passed .../passed --hash-dir ...`
    pub plan: String,
    /// The plan line taken when a commit flag reruns everything (`--passed .../none`)
    pub rerun: String,
    /// The flags a pipeline parameter turns on: parameter → flag
    pub parameter_flags: BTreeMap<String, String>,
    /// The pipeline parameters' defaults, as CircleCI writes them into the config's text
    pub parameter_defaults: BTreeMap<String, String>,
}

/// `pvN=$(cat \<<'END'` followed by `<< pipeline.x >>` on the next line.
static PIPELINE_VALUE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?m)^\s*(pv\d+)=\$\(cat \\<<'[^\n]*\n\s*<<\s*([A-Za-z0-9_.\-]+)\s*>>\s*$")
        .expect("a valid regex")
});

/// `if [ "<< pipeline.parameters.P >>" = "true" ]; then parameters="$parameters --parameter F"; fi`
static PARAMETER_FLAG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"<< pipeline\.parameters\.([A-Za-z0-9_\-]+) >>" = "true" \]; then parameters="\$parameters --parameter ([A-Za-z0-9_\-]+)""#,
    )
    .expect("a valid regex")
});

/// Reads the setup lines out of `config.yml`'s text. An error says what's missing: replay then
/// counts every job at the commits rendered with it as ran.
pub(crate) fn read(text: &str) -> Result<SetupLines, String> {
    let root: Value = serde_yaml::from_str(text).map_err(|e| format!("parsing config.yml: {e}"))?;
    let commands = run_commands(&root);
    let hash_step = commands
        .iter()
        .find(|command| {
            command
                .lines()
                .any(|line| starts(line, "cigen plan --hash-dir"))
        })
        .ok_or("the setup job has no `cigen plan --hash-dir` step")?;
    let hash = logical_lines(hash_step)
        .into_iter()
        .find(|line| starts(line, "cigen plan --hash-dir"))
        .ok_or("the setup job has no `cigen plan --hash-dir` line")?;
    let pipeline_values = PIPELINE_VALUE
        .captures_iter(hash_step)
        .map(|c| (c[1].to_string(), c[2].to_string()))
        .collect();

    let plan_step = commands
        .iter()
        .find(|command| command.contains("--circleci-continue"))
        .ok_or("the setup job has no `cigen plan --circleci-continue` step")?;
    let lines = logical_lines(plan_step);
    let continues = |line: &&String| starts(line, "cigen plan --circleci-continue");
    let plan = lines
        .iter()
        .filter(continues)
        .find(|line| line.contains("/cigen/passed\""))
        .ok_or("the setup job has no `cigen plan --circleci-continue` line that reads passes")?
        .clone();
    let rerun = lines
        .iter()
        .skip_while(|line| !line.contains("/cigen/flags/rerun\""))
        .find(continues)
        .ok_or("the setup job has no plan line for a commit flag that reruns everything")?
        .clone();

    let parameter_flags = commands
        .iter()
        .flat_map(|command| PARAMETER_FLAG.captures_iter(command))
        .map(|c| (c[1].to_string(), c[2].to_string()))
        .collect();
    Ok(SetupLines {
        hash,
        pipeline_values,
        plan,
        rerun,
        parameter_flags,
        parameter_defaults: parameter_defaults(&root),
    })
}

/// Each parameter's default as CircleCI substitutes it into the text: `true`/`false`, a
/// number, or the string itself.
pub(crate) fn parameter_defaults(root: &Value) -> BTreeMap<String, String> {
    let Some(parameters) = root.get("parameters").and_then(Value::as_mapping) else {
        return BTreeMap::new();
    };
    parameters
        .iter()
        .filter_map(|(name, parameter)| {
            let value = match parameter.get("default")? {
                Value::Bool(b) => b.to_string(),
                Value::Number(n) => n.to_string(),
                Value::String(s) => s.clone(),
                _ => return None,
            };
            Some((name.as_str()?.to_string(), value))
        })
        .collect()
}

fn starts(line: &str, prefix: &str) -> bool {
    line.trim_start().starts_with(prefix)
}

/// Every `run` step's command in every job.
fn run_commands(root: &Value) -> Vec<String> {
    let Some(jobs) = root.get("jobs").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    jobs.values()
        .filter_map(|job| job.get("steps").and_then(Value::as_sequence))
        .flatten()
        .filter_map(|step| {
            let run = step.get("run")?;
            match run {
                Value::String(command) => Some(command.clone()),
                _ => run.get("command")?.as_str().map(str::to_string),
            }
        })
        .collect()
}

/// The command's lines with backslash-newline continuations joined.
fn logical_lines(command: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    for line in command.lines() {
        match line.strip_suffix('\\') {
            Some(rest) => {
                current.push_str(rest);
                current.push(' ');
            }
            None => {
                current.push_str(line);
                lines.push(std::mem::take(&mut current));
            }
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::read;

    const CONFIG: &str = r#"
version: 2.1
parameters:
  weekly: { type: boolean, default: false }
  tag: { type: string, default: 'v1' }
jobs:
  setup:
    steps:
      - run:
          name: Hash jobs
          command: |
            set -eu
            pv0=$(cat \<<'CIGEN_PARAMETER_VALUE_END_<< pipeline.id >>'
            << pipeline.git.branch >>
            CIGEN_PARAMETER_VALUE_END_<< pipeline.id >>
            printf .)
            dir="${MOCKCI_TMP:-/tmp}/cigen/hashes"
            cigen plan --hash-dir "$dir" --job test@ab \
              --pipeline-value "pipeline.git.branch=$pv0"
      - run:
          name: Read commit flags
          command: |
            if [ "<< pipeline.parameters.weekly >>" = "true" ]; then parameters="$parameters --parameter weekly"; fi
      - run:
          name: Plan jobs
          command: |
            if [ "<< pipeline.parameters.skip_cache >>" = "true" ]; then
              cigen plan --circleci-continue "$main" --passed "${MOCKCI_TMP:-/tmp}/cigen/none" --output a || cannot_plan
            elif [ -e "${MOCKCI_TMP:-/tmp}/cigen/flags/rerun" ]; then
              cigen plan --circleci-continue "$main" --passed "${MOCKCI_TMP:-/tmp}/cigen/none" --output b || cannot_plan
            else
              cigen plan --circleci-continue "$main" --passed "${MOCKCI_TMP:-/tmp}/cigen/passed" --output c || cannot_plan
            fi
"#;

    #[test]
    fn it_reads_the_lines_a_push_runs() {
        let lines = read(CONFIG).unwrap();
        assert!(lines.hash.contains("--job test@ab"), "{}", lines.hash);
        assert!(
            lines.hash.contains("pipeline.git.branch=$pv0"),
            "the continuation is joined: {}",
            lines.hash
        );
        assert_eq!(lines.pipeline_values["pv0"], "pipeline.git.branch");
        assert!(lines.plan.contains("--output c"), "{}", lines.plan);
        assert!(lines.rerun.contains("--output b"), "{}", lines.rerun);
        assert_eq!(lines.parameter_flags["weekly"], "weekly");
        assert_eq!(lines.parameter_defaults["weekly"], "false");
        assert_eq!(lines.parameter_defaults["tag"], "v1");
    }

    #[test]
    fn a_config_without_the_steps_is_an_error() {
        assert!(read("jobs: { a: { steps: [ { run: echo } ] } }").is_err());
    }
}

//! A warning for a CircleCI `run` step that halts its job (#1116). `circleci step halt` (and
//! `circleci-agent step halt`, the same command under its older name) ends the job as a success
//! and runs none of the steps after it, `when: always` ones included. Every CircleCI job ends with
//! cigen's "Mark job passed for cigen_gate" step, and a job with a skip flow also with "Record
//! pass": after a halt neither runs, so `cigen_gate` finds no marker and fails a workflow whose
//! jobs all passed. cigen can't move those steps past the halt, so it warns instead. Only a halt
//! written in the step's own command is seen: one in a script the step runs isn't (a limit in the
//! docs).

use crate::schema::{CigenConfig, RunStep, Step};

pub const CODE: &str = "circleci_step_halt";

/// One warning per `run` step that halts its job, in a job's own steps or a command it uses,
/// when the config generates for CircleCI.
pub fn warnings(config: &CigenConfig) -> Vec<String> {
    if !config
        .providers
        .iter()
        .any(|provider| provider == "circleci")
    {
        return Vec::new();
    }
    let mut warnings = Vec::new();
    for (id, job) in &config.jobs {
        let used = crate::inputs::commands_used(config, job).unwrap_or_default();
        let own = job.steps.iter().map(|step| (None, step));
        let in_commands = used.iter().flat_map(|name| {
            (config.commands[name].steps.iter()).map(move |step| (Some(name.as_str()), step))
        });
        for (command, step) in own.chain(in_commands) {
            let Step::Run(run) = step else {
                continue;
            };
            let Some(halt) = halts(run.run.command()) else {
                continue;
            };
            let step = step_name(run);
            let place = match command {
                Some(command) => format!("its command `{command}` has a step {step} that"),
                None => format!("its step {step}"),
            };
            warnings.push(format!(
                "job `{id}`: {place} calls `{halt}`. A halt skips every later step, \
                 `when: always` included, and cigen ends every CircleCI job with steps that mark it \
                 passed (`Mark job passed for cigen_gate`, and `Record pass` in a job that can \
                 skip). So `cigen_gate` fails the workflow even when every job passed. To end \
                 early, write a file (`touch /tmp/done`) and have your later steps exit when it's \
                 there (`[ -e /tmp/done ] && exit 0`)."
            ));
        }
    }
    warnings
}

/// The step as the warning names it: its name, or its command's first line.
fn step_name(run: &RunStep) -> String {
    let named = run.name.as_deref().or(match &run.run {
        crate::schema::RunCommand::Options(options) => options.name.as_deref(),
        crate::schema::RunCommand::Command(_) => None,
    });
    match named {
        Some(name) => format!("`{name}`"),
        None => {
            let first = run.run.command().lines().next().unwrap_or_default().trim();
            format!("`{first}`")
        }
    }
}

/// The halt `command` calls, `circleci step halt` or `circleci-agent step halt`, if it calls one:
/// the three words in a row, whatever separates them from the rest of the line. A mention in a comment or an
/// `echo` counts too, since a warning there costs a reword and a missed halt fails every
/// pipeline's gate.
pub(crate) fn halts(command: &str) -> Option<&'static str> {
    let words: Vec<&str> = command
        .split(|c: char| c.is_whitespace() || ";&|()`'\"{}".contains(c))
        .filter(|word| !word.is_empty())
        .collect();
    words.windows(3).find_map(|window| {
        let program = window[0].rsplit('/').next().unwrap_or(window[0]);
        let halt = match program {
            "circleci" => "circleci step halt",
            "circleci-agent" => "circleci-agent step halt",
            _ => return None,
        };
        (window[1] == "step" && window[2] == "halt").then_some(halt)
    })
}

#[cfg(test)]
mod tests {
    use super::halts;

    #[test]
    fn either_name_of_the_halt_counts_however_it_is_written() {
        for (command, halt) in [
            ("circleci step halt", "circleci step halt"),
            ("circleci-agent step halt", "circleci-agent step halt"),
            (
                "if [ -z \"$CHANGED\" ]; then circleci-agent step halt; fi",
                "circleci-agent step halt",
            ),
            (
                "[ -e skip ] && circleci step halt\nmake test",
                "circleci step halt",
            ),
            ("/usr/local/bin/circleci step  halt", "circleci step halt"),
            ("$(circleci step halt)", "circleci step halt"),
        ] {
            assert_eq!(halts(command), Some(halt), "{command}");
        }
        for command in [
            "circleci tests split",
            "circleci step",
            "echo step halt",
            "mycircleci step halt",
            "circleci-agent stephalt",
            "make halt",
        ] {
            assert_eq!(halts(command), None, "{command}");
        }
    }
}

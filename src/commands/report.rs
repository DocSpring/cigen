//! Output shared by the commands: the `--format` choice, JSON printing, and the text form of
//! config errors.

use cigen::config::{ConfigError, ConfigErrors, ErrorCode};
use serde::Serialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum OutputFormat {
    Text,
    Json,
}

pub fn print_json(value: &impl Serialize) -> anyhow::Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

/// A command's error as config errors: the config's own, or any other failure as one error
/// with the code `error`. None for a failure that isn't the config's, kept as text.
fn config_errors(error: &anyhow::Error) -> Option<Vec<ConfigError>> {
    if let Some(errors) = error.downcast_ref::<ConfigErrors>() {
        Some(errors.0.clone())
    } else {
        error
            .downcast_ref::<ConfigError>()
            .map(|single| vec![single.clone()])
    }
}

/// Prints a command's error. As JSON, `{"errors": [...]}` on stdout, every error with its code;
/// as text, on stderr, config errors one by one with their fix, the same way for every command.
pub fn print_error(error: &anyhow::Error, format: OutputFormat) {
    let errors = config_errors(error);
    if format == OutputFormat::Json {
        let errors = errors
            .unwrap_or_else(|| vec![ConfigError::new(ErrorCode::Error, format!("{error:#}"))]);
        #[derive(Serialize)]
        struct Failure {
            errors: Vec<ConfigError>,
        }
        match serde_json::to_string_pretty(&Failure { errors }) {
            Ok(json) => println!("{json}"),
            Err(_) => eprintln!("Error: {error:#}"),
        }
        return;
    }
    let Some(errors) = errors else {
        eprintln!("Error: {error:#}");
        return;
    };
    for config_error in &errors {
        eprintln!("error: {config_error}");
    }
    let count = errors.len();
    let noun = if count == 1 { "problem" } else { "problems" };
    // `cigen validate` doesn't generate, so it never sees what only generating finds.
    let command = if errors
        .iter()
        .any(|error| error.code == ErrorCode::WorkflowTooLarge)
    {
        "generate"
    } else {
        "validate"
    };
    eprintln!(
        "\nThe config has {count} {noun}. `cigen {command} --format json` lists them as data."
    );
    if let Some(summary) = refused_summary(&errors) {
        eprintln!("{summary}");
    }
}

/// One short summary of the `refused_step` errors when there are several: how many steps in how
/// many jobs, and the two ways out, so a first run on a real project ends with what to do.
fn refused_summary(errors: &[ConfigError]) -> Option<String> {
    let refused: Vec<&ConfigError> = (errors.iter())
        .filter(|error| error.code == ErrorCode::RefusedStep)
        .collect();
    if refused.len() < 2 {
        return None;
    }
    let jobs: std::collections::BTreeSet<&str> = refused
        .iter()
        .flat_map(|error| job_names(&error.message))
        .collect();
    let jobs = match jobs.len() {
        1 => "1 job".to_string(),
        count => format!("{count} jobs"),
    };
    Some(format!(
        "cigen refused {} steps in {jobs}. A few are normal: give each `trust_inputs: \"<why>\"` \
         if its effects are\ncovered by the job's inputs, or set `strict_inputs: false` on the job, \
         workflow or project to set them aside\nwith a warning. See \
         https://cigen.dev/docs/inputs/#trusting-a-step",
        refused.len()
    ))
}

/// The jobs a `refused_step` message names, from how it starts: `` job `a` (workflow `ci`), … ``,
/// `` jobs `a`, `b` (workflow … `` or `` step 0 of command `c` (in jobs `a`, `b`): … ``.
fn job_names(message: &str) -> Vec<&str> {
    let head = message.split(": cigen can't").next().unwrap_or(message);
    let names = match head.rsplit_once("(in job") {
        Some((_, after)) => after,
        None => head.split(" (workflow").next().unwrap_or(head),
    };
    names.split('`').skip(1).step_by(2).collect()
}

#[cfg(test)]
mod tests {
    use super::job_names;

    #[test]
    fn a_refused_step_names_its_jobs() {
        for (message, jobs) in [
            (
                "job `lint` (workflow `ci`), step 0 `Lint`: cigen can't read all of it",
                vec!["lint"],
            ),
            (
                "jobs `a`, `b` (workflow `ci`), `env.HOME` set in an `env:`: cigen can't read all of it",
                vec!["a", "b"],
            ),
            (
                "step 0 `Link` of command `link_gems` (in jobs `a`, `b`): cigen can't follow what it leaves",
                vec!["a", "b"],
            ),
            (
                "step 1 of command `c` (in job `test`): cigen can't read all of it",
                vec!["test"],
            ),
        ] {
            assert_eq!(job_names(message), jobs, "{message}");
        }
    }
}

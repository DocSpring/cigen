//! `cigen trace`: a GitHub Actions run's jobs and steps as a Chrome trace (`cigen::trace`), to
//! open in Perfetto (ui.perfetto.dev) or `chrome://tracing` and see where the run's time went.

use anyhow::{Context, Result};
use cigen::trace::github::{Client, RunRef};
use clap::Args;
use std::path::PathBuf;

#[derive(Debug, Args)]
pub struct TraceArgs {
    /// The run: its URL (`https://github.com/<owner>/<repo>/actions/runs/<id>`, or an attempt's),
    /// or its ID with `--repo`
    pub run: String,

    /// The repository a run's ID is in, as `<owner>/<repo>`
    #[arg(long)]
    pub repo: Option<String>,

    /// Write the trace to this file rather than stdout
    #[arg(short, long)]
    pub output: Option<PathBuf>,
}

pub fn trace_command(args: TraceArgs) -> Result<()> {
    let run = RunRef::parse(&args.run, args.repo.as_deref())?;
    let read = Client::from_env()?.read(&run)?;
    if let Some(why) = &read.no_needs {
        eprintln!(
            "warning: cigen couldn't read the workflow's `needs` ({why}), so the critical path shows \
             only the job that finished last"
        );
    }
    let trace = cigen::trace::chrome_trace(&read.run, &read.jobs, &read.needs);
    let text = serde_json::to_string(&trace).expect("a trace serializes");
    match &args.output {
        Some(path) => {
            std::fs::write(path, text).with_context(|| format!("writing {}", path.display()))?;
            eprintln!(
                "Wrote {} ({} jobs): open it in https://ui.perfetto.dev or chrome://tracing",
                path.display(),
                read.jobs.len()
            );
        }
        None => println!("{text}"),
    }
    Ok(())
}

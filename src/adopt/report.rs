//! What `cigen adopt` did with each workflow, job and step: what it translated, what it passed
//! through, what it left out, and where the generated workflows differ from the originals.

use serde::Serialize;
use std::fmt::Write;

/// One thing adopt reports, with a stable code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Entry {
    /// What kind of entry it is: see [`Code`].
    pub code: Code,
    /// The workflow, by its file name without the extension
    #[serde(skip_serializing_if = "Option::is_none")]
    pub workflow: Option<String>,
    /// The job id
    #[serde(skip_serializing_if = "Option::is_none")]
    pub job: Option<String>,
    /// The step's position in the original job, from 0
    #[serde(skip_serializing_if = "Option::is_none")]
    pub step: Option<usize>,
    /// What happened, or what differs
    pub message: String,
}

/// The kinds of report entries. A code never changes meaning once released.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Code {
    /// Keys cigen doesn't model, kept as they are in a `github:` block
    PassedThrough,
    /// A leading `actions/checkout` step cigen's own checkout reproduces, moved to `checkout:`
    CheckoutMoved,
    /// A checkout step kept as a step: cigen's own checkout can't reproduce it
    CheckoutKept,
    /// A workflow adopt left out, with why; its original file stays the source
    WorkflowLeftOut,
    /// Where the workflow cigen generates differs from the original
    RoundTripDifference,
}

impl Code {
    /// Whether an entry of this kind means the adopted config doesn't do what the original did.
    pub fn is_problem(self) -> bool {
        matches!(self, Code::WorkflowLeftOut | Code::RoundTripDifference)
    }
}

/// Everything adopt reports.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Report {
    /// The workflows adopted, by file name
    pub adopted: Vec<String>,
    pub entries: Vec<Entry>,
}

impl Report {
    pub fn add(
        &mut self,
        code: Code,
        workflow: &str,
        job: Option<&str>,
        step: Option<usize>,
        message: impl Into<String>,
    ) {
        self.entries.push(Entry {
            code,
            workflow: Some(workflow.to_string()),
            job: job.map(str::to_string),
            step,
            message: message.into(),
        });
    }

    /// The generated workflows do what the originals did: nothing left out, no differences.
    pub fn exact(&self) -> bool {
        !self.entries.iter().any(|entry| entry.code.is_problem())
    }

    /// The report as Markdown, problems first.
    pub fn markdown(&self) -> String {
        let mut out = String::from("# cigen adopt report\n\n");
        out.push_str(if self.exact() {
            "The generated workflows do what the originals did.\n"
        } else {
            "**The generated workflows don't do exactly what the originals did.** Each difference \
             is listed below: fix the config, or accept the difference, before replacing the \
             original workflows.\n"
        });
        out.push_str(
            "\nNo job has `inputs`, so every job runs on every trigger, as before. \
             `cigen explain <job>` shows what a job's hash would cover once it has some.\n",
        );
        let sections = [
            ("Left out", Code::WorkflowLeftOut),
            ("Differences", Code::RoundTripDifference),
            ("Checkout kept as a step", Code::CheckoutKept),
            ("Checkout moved to `checkout:`", Code::CheckoutMoved),
            ("Passed through", Code::PassedThrough),
        ];
        for (title, code) in sections {
            let entries: Vec<&Entry> = self.entries.iter().filter(|e| e.code == code).collect();
            if entries.is_empty() {
                continue;
            }
            let _ = write!(out, "\n## {title}\n\n");
            for entry in entries {
                let _ = writeln!(out, "- {}: {}", entry.place(), entry.message);
            }
        }
        out
    }
}

impl Entry {
    /// `ci.yml`, `ci.yml job test` or `ci.yml job test, step 2`.
    pub fn place(&self) -> String {
        let mut place = self.workflow.clone().unwrap_or_default();
        if let Some(job) = &self.job {
            let _ = write!(place, " job `{job}`");
        }
        if let Some(step) = self.step {
            let _ = write!(place, ", step {}", step + 1);
        }
        place
    }
}

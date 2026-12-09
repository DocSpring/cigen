//! A CI run's jobs and steps as a Chrome trace (the JSON Trace Event Format, which Perfetto and
//! `chrome://tracing` read): one track per job, the wait in the queue before it, the job, and its
//! steps nested inside it, with the critical path (the chain of `needs` the run's end waited for)
//! on a track of its own. `cigen trace` reads a GitHub Actions run with [`github`] and writes it.

pub mod github;
mod needs;
mod run_ref;

pub use needs::{Lookup, Needs, workflow_needs};
use serde_json::{Value, json};

/// One run: what the trace's process is called, and its time zero.
#[derive(Debug, Clone)]
pub struct Run {
    /// `<workflow> #<number>`, with the attempt when it isn't the first
    pub title: String,
    /// When the attempt started (time zero), in microseconds since the Unix epoch
    pub created: i64,
    /// Whether the run was still going when it was read
    pub in_progress: bool,
    /// When it was read: where a job or step still running ends
    pub now: i64,
}

/// One job of the run, as the provider reports it. Times are microseconds since the Unix epoch.
#[derive(Debug, Clone)]
pub struct Job {
    /// The job's name as the run shows it (`test (2)` for a matrix instance)
    pub name: String,
    /// When it was queued
    pub created: i64,
    /// When a runner started it; `None` when it never started
    pub started: Option<i64>,
    /// When it finished; `None` while it runs
    pub completed: Option<i64>,
    /// `success`, `failure`, `skipped`, `cancelled`…; empty while it runs
    pub conclusion: String,
    /// The runner that ran it
    pub runner: String,
    /// The job's page
    pub url: String,
    pub steps: Vec<Step>,
}

/// One step of a job.
#[derive(Debug, Clone)]
pub struct Step {
    pub name: String,
    pub started: Option<i64>,
    pub completed: Option<i64>,
    pub conclusion: String,
}

/// The track that holds the critical path.
const CRITICAL_TRACK: u64 = 0;

/// The trace of `run`'s `jobs`, with the critical path through `needs`.
pub fn chrome_trace(run: &Run, jobs: &[Job], needs: &Needs) -> Value {
    chrome_trace_on(run, jobs, &critical_path(jobs, needs).jobs)
}

/// The trace of `run`'s `jobs`, with `critical` (indexes into `jobs`) as its critical path.
pub fn chrome_trace_on(run: &Run, jobs: &[Job], critical: &[usize]) -> Value {
    let mut order: Vec<usize> = (0..jobs.len()).collect();
    order.sort_by_key(|&i| {
        (
            jobs[i].started.unwrap_or(jobs[i].created),
            jobs[i].name.clone(),
        )
    });
    let at = |time: i64| time - run.created;
    let title = if run.in_progress {
        format!("{} (in progress)", run.title)
    } else {
        run.title.clone()
    };
    let mut events = vec![
        meta("process_name", 0, json!({ "name": title })),
        meta(
            "thread_name",
            CRITICAL_TRACK,
            json!({ "name": "critical path" }),
        ),
        meta(
            "thread_sort_index",
            CRITICAL_TRACK,
            json!({ "sort_index": 0 }),
        ),
    ];
    for (track, &i) in order.iter().enumerate() {
        let job = &jobs[i];
        let tid = track as u64 + 1;
        let label = if job.runner.is_empty() {
            job.name.clone()
        } else {
            format!("{} ({})", job.name, job.runner)
        };
        events.push(meta("thread_name", tid, json!({ "name": label })));
        events.push(meta("thread_sort_index", tid, json!({ "sort_index": tid })));
        let on_path = critical.contains(&i);
        for tid in std::iter::once(tid).chain(on_path.then_some(CRITICAL_TRACK)) {
            job_events(job, tid, on_path, run.now, &at, &mut events);
        }
    }
    json!({ "traceEvents": events, "displayTimeUnit": "ms" })
}

/// A job's events on track `tid`: its wait in the queue, the job, and its steps.
fn job_events(
    job: &Job,
    tid: u64,
    critical: bool,
    now: i64,
    at: &impl Fn(i64) -> i64,
    events: &mut Vec<Value>,
) {
    let args = json!({
        "conclusion": job.conclusion,
        "runner": job.runner,
        "url": job.url,
        "critical": critical,
    });
    let Some(started) = job.started else {
        // It never started: a skipped job, or one cancelled in the queue.
        let name = format!("{} ({})", job.name, or_unknown(&job.conclusion));
        events.push(json!({
            "name": name, "cat": "skipped", "ph": "i", "s": "t",
            "ts": at(job.completed.unwrap_or(job.created)), "pid": 0, "tid": tid, "args": args,
        }));
        return;
    };
    if started > job.created {
        events.push(span(
            "queued",
            "queue",
            tid,
            at(job.created),
            started - job.created,
            json!({}),
        ));
    }
    // A job still running ends now; clock skew can put its end before its start.
    let end = job.completed.unwrap_or(now.max(started)).max(started);
    let category = if job.conclusion == "skipped" {
        "skipped"
    } else {
        "job"
    };
    events.push(span(
        &job.name,
        category,
        tid,
        at(started),
        end - started,
        args,
    ));
    for step in &job.steps {
        let Some(start) = step.started else {
            continue;
        };
        // Inside the job's span, so the steps nest; a step still running ends with the job.
        let start = start.clamp(started, end);
        let stop = step.completed.unwrap_or(end).clamp(start, end);
        let conclusion = if step.completed.is_none() {
            "in progress"
        } else {
            step.conclusion.as_str()
        };
        events.push(span(
            &step.name,
            "step",
            tid,
            at(start),
            stop - start,
            json!({ "conclusion": conclusion }),
        ));
    }
}

fn or_unknown(conclusion: &str) -> &str {
    if conclusion.is_empty() {
        "not started"
    } else {
        conclusion
    }
}

fn span(name: &str, category: &str, tid: u64, ts: i64, dur: i64, args: Value) -> Value {
    json!({
        "name": name, "cat": category, "ph": "X",
        "ts": ts, "dur": dur, "pid": 0, "tid": tid, "args": args,
    })
}

fn meta(name: &str, tid: u64, args: Value) -> Value {
    json!({ "name": name, "ph": "M", "pid": 0, "tid": tid, "args": args })
}

/// The critical path: its jobs, and why it may stop short.
#[derive(Debug, Clone, Default)]
pub struct Path {
    /// Indexes into the run's jobs, first to last
    pub jobs: Vec<usize>,
    /// A job on the path the workflow file doesn't name, or a need no job of the run matches
    pub warnings: Vec<String>,
}

/// The critical path: from the job that finished last, back through the need that finished last
/// before it, to a job that needs nothing. Without `needs` it's only the job that finished last.
pub fn critical_path(jobs: &[Job], needs: &Needs) -> Path {
    let end = |job: &Job| job.completed.or(job.started).unwrap_or(job.created);
    let Some(mut current) = (0..jobs.len()).max_by_key(|&i| (end(&jobs[i]), jobs[i].name.clone()))
    else {
        return Path::default();
    };
    let mut path = Path {
        jobs: vec![current],
        warnings: Vec::new(),
    };
    loop {
        let shown = &jobs[current].name;
        if !needs.is_empty() {
            match needs.lookup(shown) {
                Lookup::One(_) => {}
                Lookup::Ambiguous(ids) => path.warnings.push(format!(
                    "`{shown}` is ambiguous: it could be the workflow file's job {}, so the critical \
                     path stops there",
                    ids.join(" or ")
                )),
                Lookup::Unknown => path.warnings.push(format!(
                    "no job in the workflow file matches `{shown}`, so the critical path stops there"
                )),
            }
        }
        let mut previous = None;
        for need in needs.of(shown) {
            let matching: Vec<usize> = (0..jobs.len())
                .filter(|&i| needs.is(&jobs[i].name, need))
                .collect();
            if matching.is_empty() {
                // A job whose name could be this need's or another's: ambiguous, not missing.
                let ambiguous = jobs.iter().find(|job| {
                    matches!(needs.lookup(&job.name), Lookup::Ambiguous(ids) if ids.contains(&need.as_str()))
                });
                path.warnings.push(match ambiguous {
                    Some(job) => format!(
                        "`{shown}` needs `{need}`, and the run's job `{}` is ambiguous between it and \
                         another, so the critical path may stop short",
                        job.name
                    ),
                    None => format!(
                        "`{shown}` needs `{need}`, which no job of the run matches, so the critical path \
                         may stop short"
                    ),
                });
            }
            previous = matching
                .into_iter()
                .filter(|i| !path.jobs.contains(i))
                .chain(previous)
                .max_by_key(|&i| (end(&jobs[i]), jobs[i].name.clone()));
        }
        let Some(previous) = previous else { break };
        path.jobs.push(previous);
        current = previous;
    }
    path.jobs.reverse();
    path
}

#[cfg(test)]
mod tests;

//! A CI run's jobs and steps as a Chrome trace (the JSON Trace Event Format, which Perfetto and
//! `chrome://tracing` read): one track per job, the wait in the queue before it, the job, and its
//! steps nested inside it, with the critical path (the chain of `needs` the run's end waited for)
//! on a track of its own. `cigen trace` reads a GitHub Actions run with [`github`] and writes it.

pub mod github;
mod needs;

pub use needs::{Needs, workflow_needs};
use serde_json::{Value, json};

/// One run: what the trace's process is called, and when the run was created (time zero).
#[derive(Debug, Clone)]
pub struct Run {
    /// `<workflow> #<number>`, with the attempt when it isn't the first
    pub title: String,
    /// When the run was created, in microseconds since the Unix epoch
    pub created: i64,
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
    let mut order: Vec<usize> = (0..jobs.len()).collect();
    order.sort_by_key(|&i| {
        (
            jobs[i].started.unwrap_or(jobs[i].created),
            jobs[i].name.clone(),
        )
    });
    let critical = critical_path(jobs, needs);
    let at = |time: i64| time - run.created;
    let mut events = vec![
        meta("process_name", 0, json!({ "name": run.title })),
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
            job_events(job, tid, on_path, &at, &mut events);
        }
    }
    json!({ "traceEvents": events, "displayTimeUnit": "ms" })
}

/// A job's events on track `tid`: its wait in the queue, the job, and its steps.
fn job_events(
    job: &Job,
    tid: u64,
    critical: bool,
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
    let end = job.completed.unwrap_or(started);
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
        let (Some(start), Some(stop)) = (step.started, step.completed) else {
            continue;
        };
        let args = json!({ "conclusion": step.conclusion });
        events.push(span(
            &step.name,
            "step",
            tid,
            at(start),
            (stop - start).max(0),
            args,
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

/// The jobs (indexes into `jobs`) on the critical path: from the job that finished last, back
/// through the need that finished last before it, to a job that needs nothing. Without `needs`
/// it's only the job that finished last.
pub fn critical_path(jobs: &[Job], needs: &Needs) -> Vec<usize> {
    let end = |job: &Job| job.completed.or(job.started).unwrap_or(job.created);
    let Some(mut current) = (0..jobs.len()).max_by_key(|&i| (end(&jobs[i]), jobs[i].name.clone()))
    else {
        return Vec::new();
    };
    let mut path = vec![current];
    while let Some(previous) = needs
        .of(&jobs[current].name)
        .iter()
        .flat_map(|need| (0..jobs.len()).filter(move |&i| needs.is(&jobs[i].name, need)))
        .filter(|i| !path.contains(i))
        .max_by_key(|&i| (end(&jobs[i]), jobs[i].name.clone()))
    {
        path.push(previous);
        current = previous;
    }
    path.reverse();
    path
}

#[cfg(test)]
mod tests;

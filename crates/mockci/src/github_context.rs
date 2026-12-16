//! The `github` context a run's expressions read, built from its event: `github.event_name`,
//! `ref`, `sha`, the repository's ids, and the event's payload (`github.event`): its
//! `repository` (`default_branch`, `id`) for every event, the pull request for
//! `pull_request_target`, the merge group's `base_ref` for `merge_group` and the cron that
//! started a `schedule` run. Jobs also find the payload at `GITHUB_EVENT_PATH`.

use crate::Event;
use crate::expr::Value;

impl Event {
    pub fn github_context(
        &self,
        workspace: &str,
        run_id: i64,
        attempt: u32,
        (repository_id, owner_id): (u64, u64),
        default_branch: &str,
        schedule: Option<&str>,
    ) -> Value {
        let ref_name = self.ref_name();
        let (head_ref, base_ref) = match self {
            Event::Push { .. }
            | Event::TagPush { .. }
            | Event::Dispatch { .. }
            | Event::MergeGroup { .. }
            | Event::OnBranch { .. } => (String::new(), String::new()),
            Event::PullRequest { head, base, .. } | Event::PullRequestTarget { head, base, .. } => {
                (head.clone(), base.clone())
            }
        };
        let repository = Value::object([
            ("default_branch", Value::string(default_branch)),
            ("id", Value::Number(repository_id as f64)),
        ]);
        let payload = match self {
            Event::PullRequestTarget {
                number,
                head,
                head_sha,
                base,
                ..
            } => Value::object([
                ("repository", repository),
                ("number", Value::Number(*number as f64)),
                (
                    "pull_request",
                    Value::object([
                        ("number", Value::Number(*number as f64)),
                        (
                            "head",
                            Value::object([
                                ("ref", Value::string(head.clone())),
                                ("sha", Value::string(head_sha.clone())),
                            ]),
                        ),
                        (
                            "base",
                            Value::object([("ref", Value::string(base.clone()))]),
                        ),
                    ]),
                ),
            ]),
            Event::Dispatch { inputs, .. } => Value::object([
                ("repository", repository),
                (
                    "inputs",
                    Value::object(
                        inputs
                            .iter()
                            .map(|(name, value)| (name.as_str(), Value::string(value.clone()))),
                    ),
                ),
            ]),
            Event::MergeGroup { base, .. } => Value::object([
                ("repository", repository),
                (
                    "merge_group",
                    Value::object([("base_ref", Value::string(format!("refs/heads/{base}")))]),
                ),
            ]),
            // The cron of the schedule that started the run.
            Event::OnBranch { name, .. } if name == "schedule" => Value::object([
                ("repository", repository),
                ("schedule", Value::string(schedule.unwrap_or_default())),
            ]),
            _ => Value::object([("repository", repository)]),
        };
        Value::object([
            ("event_name", Value::string(self.name())),
            ("ref", Value::string(self.git_ref())),
            ("ref_name", Value::string(ref_name)),
            ("head_ref", Value::string(head_ref)),
            ("base_ref", Value::string(base_ref)),
            ("sha", Value::string(self.sha())),
            ("repository", Value::string("mockci/repo")),
            ("repository_id", Value::string(repository_id.to_string())),
            ("repository_owner_id", Value::string(owner_id.to_string())),
            ("workspace", Value::string(workspace)),
            ("run_id", Value::string(run_id.to_string())),
            ("run_number", Value::string(run_id.to_string())),
            ("run_attempt", Value::string(attempt.to_string())),
            ("event", payload),
        ])
    }
}

/// The crons of a workflow's `on: schedule`, in order.
pub(crate) fn schedules(on: &serde_yaml::Value) -> Vec<String> {
    on.get("schedule")
        .and_then(serde_yaml::Value::as_sequence)
        .into_iter()
        .flatten()
        .filter_map(|entry| entry.get("cron")?.as_str().map(str::to_string))
        .collect()
}

/// The cron `github.event.schedule` holds in a run `event` starts: the one the simulator was
/// given, or the workflow's first. `None` for any other event.
pub(crate) fn schedule_cron(
    configured: Option<&String>,
    on: &serde_yaml::Value,
    event: &Event,
) -> Option<String> {
    (event.name() == "schedule")
        .then(|| {
            configured
                .cloned()
                .or_else(|| schedules(on).into_iter().next())
        })
        .flatten()
}

impl crate::Simulator {
    /// The cron of the GitHub schedule that starts the next `schedule` runs, which they read as
    /// `github.event.schedule` (the workflow's first schedule by default). It must be one of
    /// the workflow's.
    pub fn github_schedule(&mut self, cron: &str) -> &mut Self {
        self.github_schedule = Some(cron.to_string());
        self
    }
}

//! The `github` context a run's expressions read, built from its event: `github.event_name`,
//! `ref`, `sha`, the repository's ids, and the event's payload (`github.event`): its
//! `repository` (`default_branch`, `id`) for every event, and the pull request for
//! `pull_request_target`. Jobs also find the payload at `GITHUB_EVENT_PATH`.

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

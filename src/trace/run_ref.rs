//! Which GitHub Actions run `cigen trace` reads: a run's URL, or its ID and repository.

use anyhow::{Context, Result, ensure};

/// Which run to read: `owner/repo`, the run's ID, and an attempt (the run's latest when `None`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunRef {
    pub repo: String,
    pub id: u64,
    pub attempt: Option<u64>,
}

impl RunRef {
    /// A run's page (`https://github.com/<owner>/<repo>/actions/runs/<id>`, with
    /// `/attempts/<n>` or `/job/<id>` after it), or its ID with `repo` naming the repository.
    pub fn parse(text: &str, repo: Option<&str>) -> Result<Self> {
        let text = text.trim();
        if let Ok(id) = text.parse::<u64>() {
            let repo = repo.context(
                "a run's ID alone doesn't say which repository it's in: add `--repo <owner>/<repo>`, \
                 or give the run's URL",
            )?;
            ensure!(
                valid_repo(repo),
                "`--repo` must be `<owner>/<repo>`, not `{repo}`"
            );
            return Ok(Self {
                repo: repo.to_string(),
                id,
                attempt: None,
            });
        }
        let path = text
            .split_once("://")
            .map_or(text, |(_, rest)| rest)
            .split(['?', '#'])
            .next()
            .unwrap_or_default();
        let parts: Vec<&str> = path.split('/').filter(|part| !part.is_empty()).collect();
        let shape = || {
            anyhow::anyhow!(
                "`{text}` isn't a run: give its URL (`https://github.com/<owner>/<repo>/actions/runs/<id>`) \
                 or its ID with `--repo`"
            )
        };
        let [_host, owner, name, "actions", "runs", id, rest @ ..] = parts.as_slice() else {
            return Err(shape());
        };
        let id = id.parse::<u64>().map_err(|_| shape())?;
        let repo = format!("{owner}/{name}");
        ensure!(
            valid_repo(&repo),
            "`{text}` doesn't name a repository as `<owner>/<repo>`"
        );
        let attempt = match rest {
            ["attempts", attempt, ..] => Some(attempt.parse::<u64>().map_err(|_| shape())?),
            _ => None,
        };
        Ok(Self { repo, id, attempt })
    }
}

fn valid_repo(repo: &str) -> bool {
    let mut parts = repo.split('/');
    let ok = |part: Option<&str>| {
        part.is_some_and(|part| {
            !matches!(part, "" | "." | "..")
                && part
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        })
    };
    ok(parts.next()) && ok(parts.next()) && parts.next().is_none()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_run_by_url_or_by_id_and_repo() {
        let url = RunRef::parse("https://github.com/o/r/actions/runs/42", None).unwrap();
        assert_eq!(
            url,
            RunRef {
                repo: "o/r".into(),
                id: 42,
                attempt: None
            }
        );
        let attempt = RunRef::parse(
            "https://github.com/o/r/actions/runs/42/attempts/3?pr=1",
            None,
        )
        .unwrap();
        assert_eq!(attempt.attempt, Some(3));
        let job = RunRef::parse("github.com/o/r/actions/runs/42/job/7", None).unwrap();
        assert_eq!((job.id, job.attempt), (42, None));
        let id = RunRef::parse("42", Some("o/r")).unwrap();
        assert_eq!(id.repo, "o/r");
        for bad in [
            "42",
            "https://github.com/o/r/pull/1",
            "https://github.com/o/r/actions/runs/x",
        ] {
            assert!(RunRef::parse(bad, None).is_err(), "{bad}");
        }
        assert!(RunRef::parse("42", Some("o/r/x")).is_err());
        assert!(RunRef::parse("42", Some("../x")).is_err());
    }
}

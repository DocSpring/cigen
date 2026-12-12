//! Two jobs that one job needs, whose `artifacts:` share a path. Each producer's outputs are
//! unpacked over the dependent's checkout, and the unpack clears each output first, so the
//! second producer's files would replace the first's. The dependent would run with half its
//! inputs and no error.

use super::code::ErrorCode;
use super::error::ConfigError;
use crate::schema::CigenConfig;

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut errors = Vec::new();
    for (id, job) in &config.jobs {
        let producers: Vec<(&String, &str)> = job
            .needs
            .iter()
            .filter_map(|need| Some((need, config.jobs.get(need)?)))
            .flat_map(|(need, producer)| {
                producer
                    .artifacts
                    .iter()
                    .map(move |artifact| (need, artifact.path.as_str()))
            })
            .collect();
        for (index, (first, first_path)) in producers.iter().enumerate() {
            let Some((second, second_path)) = producers[index + 1..]
                .iter()
                .find(|(other, path)| other != first && overlap(first_path, path))
            else {
                continue;
            };
            let workflow = job.workflow.as_deref().unwrap_or_default();
            errors.push(
                ConfigError::new(
                    ErrorCode::InvalidArtifacts,
                    format!(
                        "job `{id}` needs `{first}` and `{second}`, whose artifacts `{first_path}` and `{second_path}` overlap, so one's outputs would replace the other's in `{id}`'s checkout"
                    ),
                )
                .at(&["workflows", workflow, "jobs", id, "needs"])
                .suggest(format!(
                    "Give `{first}` and `{second}` outputs in separate directories (`dist/{first}`, `dist/{second}`)."
                )),
            );
        }
    }
    errors
}

/// Whether one path is the other or lies under it.
fn overlap(a: &str, b: &str) -> bool {
    let a = a.trim_end_matches('/');
    let b = b.trim_end_matches('/');
    a == b || b.starts_with(&format!("{a}/")) || a.starts_with(&format!("{b}/"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_path_overlaps_itself_and_what_is_under_it() {
        assert!(super::overlap("dist", "dist/"));
        assert!(super::overlap("dist", "dist/app"));
        assert!(super::overlap("dist/app/", "dist"));
        assert!(!super::overlap("dist", "distribution"));
        assert!(!super::overlap("dist/a", "dist/b"));
    }
}

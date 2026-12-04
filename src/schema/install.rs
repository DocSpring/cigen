//! How a generated workflow gets cigen onto the runner.

use schemars::JsonSchema;
use serde::Deserialize;
use serde_yaml::Value;

/// How generated workflows get cigen onto the runner for the jobs that need it.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize, JsonSchema)]
#[serde(try_from = "Value")]
#[schemars(with = "InstallDocument")]
pub enum CigenInstall {
    /// Download the cigen release that generated the workflow, check its checksum and put it on
    /// `PATH`.
    #[default]
    Release,
    /// Take cigen from a job in the same workflow that builds it and uploads it as the
    /// `cigen-bin` artifact.
    Job(String),
}

impl CigenInstall {
    /// The job that builds cigen, with `cigen_install: { job: <id> }`.
    pub fn job(&self) -> Option<&str> {
        match self {
            Self::Release => None,
            Self::Job(job) => Some(job),
        }
    }
}

impl TryFrom<Value> for CigenInstall {
    type Error = String;

    fn try_from(value: Value) -> Result<Self, Self::Error> {
        match &value {
            Value::String(mode) if mode == "release" => return Ok(Self::Release),
            Value::Mapping(map) if map.len() == 1 => {
                if let Some(Value::String(job)) = map.get("job") {
                    return Ok(Self::Job(job.clone()));
                }
            }
            _ => {}
        }
        let written = serde_yaml::to_string(&value).unwrap_or_default();
        Err(format!(
            "`cigen_install` must be `release` or `{{ job: <id> }}`, not `{}`",
            written.trim()
        ))
    }
}

/// The shapes `cigen_install` takes, for the JSON schema.
#[derive(JsonSchema)]
#[serde(untagged)]
#[allow(dead_code)]
enum InstallDocument {
    /// `release` (the default): download the cigen release that generated the workflow, check
    /// its checksum and put it on `PATH`.
    Mode(InstallMode),
    /// `{ job: <id> }`: take cigen from a job in the same workflow that builds it and uploads it
    /// as the `cigen-bin` artifact (cigen's own repository tests itself this way).
    Job(InstallJob),
}

#[derive(JsonSchema)]
#[serde(rename_all = "snake_case")]
#[allow(dead_code)]
enum InstallMode {
    Release,
}

#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
#[allow(dead_code)]
struct InstallJob {
    /// The job that builds cigen
    job: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn release_or_a_job() {
        let parse = |yaml: &str| serde_yaml::from_str::<CigenInstall>(yaml);
        assert_eq!(parse("release").unwrap(), CigenInstall::Release);
        assert_eq!(
            parse("{ job: build_cigen }").unwrap(),
            CigenInstall::Job("build_cigen".into())
        );
        let error = parse("build").unwrap_err().to_string();
        assert!(
            error.contains("must be `release` or `{ job: <id> }`"),
            "{error}"
        );
        assert!(parse("{ job: a, image: b }").is_err());
    }
}

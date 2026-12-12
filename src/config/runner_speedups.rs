//! `runner_speedups: { docker_ram_disk }` is checked for every job, wherever it's set: a size
//! `tmpfs` takes, never zero (`size=0` is no limit), so a job that gains a Docker step later
//! can't turn a typo into a mount option.

use super::code::ErrorCode;
use super::error::ConfigError;
use super::modules::job_path;
use crate::schema::{CigenConfig, RunnerSpeedupsSetting, is_tmpfs_size};

pub fn check(config: &CigenConfig) -> Vec<ConfigError> {
    let mut levels: Vec<(Vec<String>, &RunnerSpeedupsSetting)> = Vec::new();
    if let Some(setting) = &config.runner_speedups {
        levels.push((Vec::new(), setting));
    }
    for (name, workflow) in &config.workflows {
        if let Some(setting) = &workflow.runner_speedups {
            levels.push((vec!["workflows".into(), name.clone()], setting));
        }
    }
    for (id, job) in &config.jobs {
        if let Some(setting) = &job.runner_speedups {
            levels.push((job_path(id, job), setting));
        }
    }
    let mut errors = Vec::new();
    for (mut at, setting) in levels {
        let RunnerSpeedupsSetting::Each(each) = setting else {
            continue;
        };
        let Some(size) = &each.docker_ram_disk else {
            continue;
        };
        if is_tmpfs_size(size) {
            continue;
        }
        at.extend(["runner_speedups".to_string(), "docker_ram_disk".to_string()]);
        errors.push(
            ConfigError::new(
                ErrorCode::InvalidRunnerSpeedups,
                format!("`docker_ram_disk: {size}` isn't a size the RAM disk can take"),
            )
            .at(&at)
            .suggest("Write a number with k, m or g after it (`8g`), or a percentage of memory (`50%`). Zero is refused: tmpfs reads it as no limit."),
        );
    }
    errors
}

//! A job with `parallelism`: each container runs every step with its own `CIRCLE_NODE_INDEX`,
//! home and `/tmp`, and the job fails if any container does.

use crate::report::{JobReport, Outcome};

/// One report for the job's containers, in node order. With several, each step's name ends in
/// its container (`Run tests (node 1)`).
pub fn merge(mut containers: Vec<JobReport>) -> JobReport {
    if containers.len() == 1 {
        return containers.remove(0);
    }
    let mut merged = containers
        .last()
        .cloned()
        .expect("a job runs in at least one container");
    merged.result = if containers.iter().any(|c| c.result == Outcome::Failure) {
        Outcome::Failure
    } else {
        Outcome::Success
    };
    merged.steps = Vec::new();
    merged.outputs.clear();
    for (index, container) in containers.into_iter().enumerate() {
        for mut step in container.steps {
            step.name = format!("{} (node {index})", step.name);
            merged.steps.push(step);
        }
        merged.outputs.extend(container.outputs);
    }
    merged
}

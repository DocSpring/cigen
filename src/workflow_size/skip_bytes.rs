//! How many bytes of a generated GitHub workflow its skip machinery takes, measured from the
//! text: the steps that hash a job, look its pass up and record it (cigen's skip actions'
//! `uses:` steps, or the same steps inline), and the condition each of the job's own steps
//! carries so it doesn't run on a skip.

/// What the skip machinery of a workflow takes.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct SkipBytes {
    /// The jobs that have any.
    pub jobs: usize,
    pub bytes: usize,
}

/// The names of the steps cigen writes inline for a job that skips: under the planner, or
/// where its checkout can't hold cigen's skip actions.
const INLINE_STEPS: &[&str] = &[
    "name: Install cigen",
    "name: Compute source hash",
    "name: Restore skip cache",
    "name: Skip job (cached)",
    "name: Record job completion",
    "name: Save skip cache",
];

/// The conditions a job's own steps carry: with cigen's skip actions, and inline.
const GUARDS: &[&str] = &[
    "steps.cigen.outputs.run != 'false'",
    "steps.job_skip_cache.outputs.cache-hit != 'true' || github.event_name == 'schedule'",
];

/// Measures `content`, a workflow cigen generated: a step is a `- ` item four spaces in, under a
/// job two spaces in, as cigen writes them.
pub fn measure(content: &str) -> SkipBytes {
    let mut total = SkipBytes::default();
    let mut job_bytes = 0;
    let mut step = String::new();
    let finish_step = |step: &mut String, job_bytes: &mut usize| {
        if step.is_empty() {
            return;
        }
        let machinery = step.contains("uses: ./.github/cigen/skip-")
            || step.lines().any(|line| {
                INLINE_STEPS
                    .iter()
                    .any(|name| line.trim_start_matches("- ").trim().starts_with(name))
            });
        if machinery {
            *job_bytes += step.len();
        } else {
            for line in step.lines() {
                if let Some(guard) = GUARDS.iter().find(|guard| line.contains(*guard)) {
                    // The guard, and what joins it to the step's own `if:` or makes one.
                    *job_bytes +=
                        if line.trim_start().trim_start_matches("- ") == format!("if: {guard}") {
                            line.len() + 1
                        } else {
                            guard.len() + "() && ()".len()
                        };
                }
            }
        }
        step.clear();
    };
    for line in content.split_inclusive('\n') {
        let indent = line.len() - line.trim_start_matches(' ').len();
        let starts_step = indent == 4 && line[4..].starts_with("- ");
        let ends_job = !line.trim().is_empty() && indent <= 4 && !starts_step;
        if starts_step || ends_job {
            finish_step(&mut step, &mut job_bytes);
        }
        if ends_job && indent <= 2 && job_bytes > 0 {
            total.jobs += 1;
            total.bytes += job_bytes;
            job_bytes = 0;
        }
        if starts_step
            || (!step.is_empty() && indent > 4)
            || (!step.is_empty() && line.trim().is_empty())
        {
            step.push_str(line);
        }
    }
    finish_step(&mut step, &mut job_bytes);
    if job_bytes > 0 {
        total.jobs += 1;
        total.bytes += job_bytes;
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_counts_the_skip_steps_and_each_guard() {
        let start = "    - id: cigen\n      uses: ./.github/cigen/skip-start\n      with:\n        job: a\n";
        let end = "    - if: success()\n      uses: ./.github/cigen/skip-end\n";
        let own = "    - run: make\n      if: steps.cigen.outputs.run != 'false'\n";
        let combined =
            "    - run: make\n      if: (failure()) && (steps.cigen.outputs.run != 'false')\n";
        let plain = "    - run: echo\n";
        let workflow = format!(
            "on: push\njobs:\n  a:\n    runs-on: x\n    steps:\n{start}{own}{combined}{plain}{end}  b:\n    steps:\n{plain}"
        );
        let measured = measure(&workflow);
        let guard = "      if: steps.cigen.outputs.run != 'false'\n".len();
        let joined = "steps.cigen.outputs.run != 'false'".len() + 8;
        assert_eq!(
            measured,
            SkipBytes {
                jobs: 1,
                bytes: start.len() + end.len() + guard + joined,
            }
        );
    }
}

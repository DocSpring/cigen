//! Which jobs `changed_from_main:` leaves out (#836). A marked job with inputs runs only when its
//! hash differs from the baseline a push to `main` recorded for the branch's merge base with
//! `main` (`cigen baseline` and the setup job's cache lookups find it). A marked job without
//! inputs follows the marked jobs it needs: it's left out with any of them. On `main` itself
//! every marked job is left out, as nothing there differs from `main`.
//!
//! Every doubt runs the job: no baselines looked up (`None`), a baseline that wasn't found, or a
//! hash `cigen plan` couldn't work out (it's looked up under a key nothing was recorded under).

use crate::schema::CigenConfig;
use std::collections::BTreeSet;

/// What the setup job found.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Baselines {
    /// The pipeline is a push to `main`.
    pub on_main: bool,
    /// The marked jobs whose hash matched the baseline at the merge base, by generated name.
    pub matched: BTreeSet<String>,
}

/// What `changed_from_main:` decides.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Decision {
    /// Every marked job, by generated name.
    pub marked: BTreeSet<String>,
    /// Those the pipeline leaves out.
    pub off: BTreeSet<String>,
}

/// Decides for what the setup job found. `config` must have its jobs expanded, so the names are
/// those the generated config uses.
pub fn decide(config: &CigenConfig, baselines: Option<&Baselines>) -> Decision {
    let mut decision = Decision::default();
    for (name, job) in &config.jobs {
        if !job.changed_from_main {
            continue;
        }
        decision.marked.insert(name.clone());
        let Some(baselines) = baselines else {
            continue;
        };
        if baselines.on_main || (!job.inputs.is_empty() && baselines.matched.contains(name)) {
            decision.off.insert(name.clone());
        }
    }
    // A marked job goes with any marked job it needs, through a chain of them.
    loop {
        let follows: Vec<String> = (config.jobs.iter())
            .filter(|(name, job)| job.changed_from_main && !decision.off.contains(*name))
            .filter(|(_, job)| job.needs.iter().any(|need| decision.off.contains(need)))
            .map(|(name, _)| name.clone())
            .collect();
        if follows.is_empty() {
            return decision;
        }
        decision.off.extend(follows);
    }
}

#[cfg(test)]
mod tests {
    use super::{Baselines, decide};
    use crate::schema::{CigenConfig, Job};
    use std::collections::BTreeSet;

    fn job(marked: bool, inputs: bool, needs: &[&str]) -> Job {
        let mut job: Job =
            serde_yaml::from_str(if inputs { "inputs: ['src/**']" } else { "{}" }).unwrap();
        job.changed_from_main = marked;
        job.needs = needs.iter().map(|need| need.to_string()).collect();
        job
    }

    fn config() -> CigenConfig {
        let mut config = CigenConfig::default();
        config.jobs.insert("build".into(), job(true, true, &[]));
        config
            .jobs
            .insert("approve".into(), job(true, false, &["build"]));
        config
            .jobs
            .insert("deploy".into(), job(true, false, &["approve"]));
        config.jobs.insert("test".into(), job(false, true, &[]));
        config
    }

    fn names(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|name| name.to_string()).collect()
    }

    #[test]
    fn a_matched_build_takes_its_chain_out_with_it() {
        let matched = Baselines {
            on_main: false,
            matched: names(&["build"]),
        };
        let decision = decide(&config(), Some(&matched));
        assert_eq!(decision.marked, names(&["approve", "build", "deploy"]));
        assert_eq!(decision.off, names(&["approve", "build", "deploy"]));
    }

    #[test]
    fn every_doubt_runs_the_chain() {
        assert!(decide(&config(), None).off.is_empty());
        assert!(
            decide(&config(), Some(&Baselines::default()))
                .off
                .is_empty()
        );
        // A match for a job without inputs means nothing: only its build decides.
        let follower = Baselines {
            on_main: false,
            matched: names(&["deploy"]),
        };
        assert!(decide(&config(), Some(&follower)).off.is_empty());
    }

    #[test]
    fn main_leaves_every_marked_job_out() {
        let main = Baselines {
            on_main: true,
            matched: BTreeSet::new(),
        };
        assert_eq!(
            decide(&config(), Some(&main)).off,
            names(&["approve", "build", "deploy"])
        );
    }
}

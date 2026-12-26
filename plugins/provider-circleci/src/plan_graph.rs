//! `.circleci/graph.yml`: the job graph `cigen plan --circleci-continue` plans with, beside the
//! config it continues. Each job's `after` jobs, the needs whose outputs it restores, each placed
//! job's forms and the jobs that run only when a job is placed. The setup job's plan commands
//! name the file (`--graph`) rather than listing the graph as flags: CircleCI passes a step's
//! command to bash as one argument, which Linux caps at 128 KiB, and a few hundred edges, written
//! once for each plan command, reached it. The file is generated with the configs, so
//! `cigen generate --check` checks it, and the setup job's checkout has it, `.circleci/` with them.

use crate::context::{CircleciContext, JobVariant};
use anyhow::Result;
use serde_yaml::{Mapping, Value};

/// Where the graph is written, from the output directory.
pub(crate) const GRAPH: &str = ".circleci/graph.yml";

/// What the plan reads: each list as the flag of the same name would take it.
#[derive(Debug, Default)]
pub(crate) struct Graph {
    /// `<job>=<a job in its after>`: edges it consumes nothing over (`--after`)
    pub after: Vec<String>,
    /// `<job>=<a need whose outputs it restores>` (`--restores`)
    pub restores: Vec<String>,
    /// Each placed job's forms (`--form`)
    pub forms: Vec<String>,
    /// `<job>=<placement>,...` for each job that runs only when a job is placed (`--when-placed`)
    pub when_placed: Vec<String>,
}

impl Graph {
    /// The graph of every job the setup job plans.
    pub(crate) fn of(context: &CircleciContext, job_variants: &[JobVariant]) -> Result<Self> {
        // The edges a job consumes nothing over: a job in its `after` may stay out while it runs.
        let after = (job_variants.iter())
            .flat_map(|variant| {
                (variant.job.after.iter()).map(|after| format!("{}={after}", variant.variant_name))
            })
            .collect();
        // The edges a job restores its need's outputs over, so the need may skip while it runs.
        // Only the producers a job takes outputs from: every other edge holds its need.
        let mut restores = Vec::new();
        for variant in job_variants {
            for producer in crate::outputs::received(variant.job, context)? {
                restores.push(format!("{}={}", variant.variant_name, producer.id));
            }
        }
        Ok(Self {
            after,
            restores,
            forms: crate::placements::form_specs(context),
            when_placed: crate::placements::when_placed_specs(context),
        })
    }

    fn is_empty(&self) -> bool {
        self.after.is_empty()
            && self.restores.is_empty()
            && self.forms.is_empty()
            && self.when_placed.is_empty()
    }

    /// The plan and hash commands' flags naming the file and the SHA-256 of what the provider
    /// wrote into it (the file after cigen's header), or nothing with no graph to read. A file
    /// that doesn't match (a commit that regenerated the configs but not the graph, or edited
    /// it) fails the plan, so every job runs: an old graph could hold back a need whose outputs
    /// a job now restores.
    pub(crate) fn arg(&self) -> Result<String> {
        Ok(match self.yaml()? {
            None => String::new(),
            Some(yaml) => format!(
                " --graph {GRAPH} --graph-sha256 {}",
                cigen::generated::sha256_hex(&yaml)
            ),
        })
    }

    /// The file's YAML, or None with no graph to write.
    pub(crate) fn yaml(&self) -> Result<Option<String>> {
        if self.is_empty() {
            return Ok(None);
        }
        // Each list under its name, in the order `cigen plan` documents them, an empty one left
        // out.
        let mut root = Mapping::new();
        for (name, list) in [
            ("after", &self.after),
            ("restores", &self.restores),
            ("forms", &self.forms),
            ("when_placed", &self.when_placed),
        ] {
            if !list.is_empty() {
                let items = list
                    .iter()
                    .map(|item| Value::String(item.clone()))
                    .collect();
                root.insert(name.into(), Value::Sequence(items));
            }
        }
        Ok(Some(serde_yaml::to_string(&root)?))
    }
}

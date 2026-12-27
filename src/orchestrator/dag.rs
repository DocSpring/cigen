use anyhow::{Context, Result, bail};
use petgraph::algo::{is_cyclic_directed, toposort};
use petgraph::graph::{DiGraph, NodeIndex};
use std::collections::{BTreeMap, BTreeSet};

use super::job_names;
use crate::schema::{CigenConfig, Job, JobMatrix, MatrixScalar, WorkflowConfig};

/// A concrete job instance after matrix expansion
#[derive(Debug, Clone, PartialEq)]
pub struct ConcreteJob {
    /// Original job ID from cigen.yml
    pub job_id: String,
    /// Unique instance ID (job_id for non-matrix, job_id-value1-value2 for matrix)
    pub instance_id: String,
    /// Stage this instance belongs to
    pub stage: String,
    /// Matrix variable values for this instance (empty for non-matrix jobs)
    pub matrix_values: BTreeMap<String, String>,
    /// The job definition
    pub job: Job,
}

/// DAG builder and manager for cigen jobs
#[derive(Debug)]
pub struct JobDAG {
    /// The directed graph of job dependencies
    graph: DiGraph<String, ()>,
    /// Map from instance ID to graph node index
    node_map: BTreeMap<String, NodeIndex>,
    /// Map from instance ID to concrete job
    jobs: BTreeMap<String, ConcreteJob>,
}

impl JobDAG {
    /// Build a DAG from cigen configuration
    pub fn build(config: &CigenConfig) -> Result<Self> {
        let mut graph = DiGraph::new();
        let mut node_map = BTreeMap::new();
        let mut jobs = BTreeMap::new();
        let mut names = BTreeMap::new();

        // 1. Expand matrix jobs into concrete instances
        for job_id in config.jobs.keys() {
            for instance in job_instances(config, job_id)? {
                job_names::check_unique(
                    &mut names,
                    &instance.instance_id,
                    job_id,
                    &instance.matrix_values,
                )?;
                let instance_id = instance.instance_id.clone();
                let node = graph.add_node(instance_id.clone());
                node_map.insert(instance_id.clone(), node);
                jobs.insert(instance_id, instance);
            }
        }

        // 2. Resolve Dependencies and Update Jobs
        // We need to iterate keys to avoid borrowing issues
        let instance_ids: Vec<String> = jobs.keys().cloned().collect();

        for instance_id in instance_ids {
            let dependent_node = node_map[&instance_id];

            // We need to clone the job to read it, then we'll update it back
            let mut concrete_job = jobs.get(&instance_id).unwrap().clone();

            let workflow_name = concrete_job.job.workflow.as_deref().unwrap_or("main");
            let default_config = WorkflowConfig::default();
            let wf_config = config
                .workflows
                .get(workflow_name)
                .unwrap_or(&default_config);

            let mut new_needs = BTreeSet::new();
            // The instances its `after` entries name, which consume nothing (also in `needs`).
            let mut new_after = BTreeSet::new();
            // The instances some other `needs` entry, or its stage, names: those it may consume.
            let mut consumed = BTreeSet::new();

            // 2a. Explicit Dependencies: an exact instance id, or every instance of a job id.
            // With stage prefixing, a job takes the instances in its own stage when there are
            // any, and otherwise those in every other stage (an approval stage that gates the
            // builds of every region).
            for needed_job_id in &concrete_job.job.needs {
                let matched = resolve_need(
                    &jobs,
                    &concrete_job,
                    needed_job_id,
                    should_prefix(&concrete_job.stage, wf_config),
                );
                if matched.is_empty() {
                    bail!(
                        "Job '{}' depends on '{}', but no matching job instance exists",
                        instance_id,
                        needed_job_id
                    );
                }
                let after = concrete_job.job.after.contains(needed_job_id);
                for candidate_id in matched {
                    graph.update_edge(node_map[&candidate_id], dependent_node, ());
                    if after {
                        new_after.insert(candidate_id.clone());
                    } else {
                        consumed.insert(candidate_id.clone());
                    }
                    new_needs.insert(candidate_id);
                }
            }

            // 2b. Stage Dependencies (Implicit)
            if let Some(stage_def) = wf_config
                .stages
                .iter()
                .find(|s| s.name == concrete_job.stage)
            {
                for needed_stage_name in &stage_def.needs {
                    for (candidate_id, candidate) in &jobs {
                        if &candidate.stage == needed_stage_name {
                            // Only depend on jobs in the same workflow
                            if candidate.job.workflow == concrete_job.job.workflow {
                                consumed.insert(candidate_id.clone());
                                new_needs.insert(candidate_id.clone());
                                graph.update_edge(node_map[candidate_id], dependent_node, ());
                            }
                        }
                    }
                }
            }

            // Update the job with fully resolved needs
            concrete_job.job.needs = new_needs.into_iter().collect();
            concrete_job.job.needs.sort(); // Deterministic output
            // An instance a consuming entry also names is a need: `after` never weakens one.
            concrete_job.job.after = new_after.difference(&consumed).cloned().collect();
            jobs.insert(instance_id, concrete_job);
        }

        let dag = Self {
            graph,
            node_map,
            jobs,
        };

        // Check for cycles
        if dag.has_cycles() {
            let cycles = dag.find_cycles();
            bail!("Circular dependencies detected in job graph: {:?}", cycles);
        }

        Ok(dag)
    }

    /// Check if the graph has any cycles
    pub fn has_cycles(&self) -> bool {
        is_cyclic_directed(&self.graph)
    }

    /// Get a topologically sorted list of job instances
    pub fn topological_sort(&self) -> Result<Vec<String>> {
        match toposort(&self.graph, None) {
            Ok(sorted_nodes) => {
                let sorted_jobs = sorted_nodes
                    .into_iter()
                    .map(|node| self.graph[node].clone())
                    .collect();
                Ok(sorted_jobs)
            }
            Err(_) => bail!("Cannot perform topological sort: graph contains cycles"),
        }
    }

    /// Get all concrete job instances
    pub fn jobs(&self) -> &BTreeMap<String, ConcreteJob> {
        &self.jobs
    }

    /// Get a specific concrete job by instance ID
    pub fn get_job(&self, instance_id: &str) -> Option<&ConcreteJob> {
        self.jobs.get(instance_id)
    }

    /// Get all jobs that directly depend on the given job instance
    pub fn get_dependents(&self, instance_id: &str) -> Vec<String> {
        if let Some(&node) = self.node_map.get(instance_id) {
            self.graph
                .neighbors(node)
                .map(|n| self.graph[n].clone())
                .collect()
        } else {
            Vec::new()
        }
    }

    /// Get all jobs that the given job instance depends on
    pub fn get_dependencies(&self, instance_id: &str) -> Vec<String> {
        if let Some(&node) = self.node_map.get(instance_id) {
            self.graph
                .neighbors_directed(node, petgraph::Direction::Incoming)
                .map(|n| self.graph[n].clone())
                .collect()
        } else {
            Vec::new()
        }
    }

    /// Find cycles in the graph
    pub fn find_cycles(&self) -> Vec<Vec<String>> {
        let mut cycles = Vec::new();
        let sccs = petgraph::algo::kosaraju_scc(&self.graph);

        for scc in sccs {
            if scc.len() > 1 {
                let cycle: Vec<String> = scc
                    .into_iter()
                    .map(|node| self.graph[node].clone())
                    .collect();
                cycles.push(cycle);
            } else if scc.len() == 1 {
                let node = scc[0];
                if self.graph.contains_edge(node, node) {
                    cycles.push(vec![self.graph[node].clone()]);
                }
            }
        }

        cycles
    }

    /// Get the underlying graph for visualization
    pub fn graph(&self) -> &DiGraph<String, ()> {
        &self.graph
    }
}

/// The instances of `job_id`, named as they're generated: the job itself, or one per entry of
/// its `matrix:`. A job that stands for one instance (a hash step's view, `matrix_source` set)
/// has its matrix job's instances, so the other jobs' needs on them still resolve.
pub fn job_instances(config: &CigenConfig, job_id: &str) -> Result<Vec<ConcreteJob>> {
    let job = &config.jobs[job_id];
    let job = job.matrix_source.as_deref().unwrap_or(job);
    let default_config = WorkflowConfig::default();
    let wf_config = config
        .workflows
        .get(job.workflow.as_deref().unwrap_or("main"))
        .unwrap_or(&default_config);
    let inlined;
    let job = if job.matrix.is_some() {
        inlined = super::matrix_commands::inline(job, &config.commands)
            .with_context(|| format!("job `{job_id}`"))?;
        &inlined
    } else {
        job
    };
    let mut instances = expand_matrix_job(job_id, job, wf_config)?;
    for instance in &mut instances {
        instance.instance_id = job_names::provider_job_name(job_id, &instance.instance_id)?;
        // A matrix instance's name holds every value of its row, so it can pass GitHub's limit
        // on a job id (#1100). A job without a matrix keeps its name: one too long fails the
        // provider's check.
        if job.matrix.is_some() {
            instance.instance_id = job_names::fit(&instance.instance_id);
        }
        // A paired entry (`build-${{ matrix.v }}`) names an instance, so it's cleaned as instance
        // names are: with `v: '3.2'` it waits for `build-3_2`.
        let paired = |written: &[String], resolved: &mut Vec<String>| {
            for (written, resolved) in written.iter().zip(resolved.iter_mut()) {
                if written.contains("${{") {
                    *resolved = job_names::fit(&job_names::clean(resolved));
                }
            }
        };
        paired(&job.needs, &mut instance.job.needs);
        paired(&job.after, &mut instance.job.after);
    }
    Ok(instances)
}

/// Expand a job with matrix into multiple concrete instances
fn expand_matrix_job(
    job_id: &str,
    job: &Job,
    wf_config: &WorkflowConfig,
) -> Result<Vec<ConcreteJob>> {
    let default_stage = job.stage.clone().unwrap_or_else(|| "default".to_string());

    // Derive base name by stripping path prefix if it matches stage?
    // Actually, we want to strip the directory path entirely for the base name used in ID generation
    // e.g. "deploy/pre_release" -> "pre_release"
    // But if we have "ci/rspec", stage="ci". "ci_rspec".
    // If we have "deploy/pre_release", stage="deploy_us". "deploy_us_pre_release".
    // So we just want the file stem.
    let base_short_name = job_id.split('/').next_back().unwrap_or(job_id);

    // Sanitize base name (replace / with _ just in case, though split should handle it)
    let base_clean_name = base_short_name.replace('/', "_");

    match &job.matrix {
        None => {
            let stage = default_stage;
            let instance_id = unsplit_id(job_id, job, wf_config);

            Ok(vec![ConcreteJob {
                job_id: job_id.to_string(),
                instance_id,
                stage,
                matrix_values: BTreeMap::new(),
                job: job.clone(),
            }])
        }
        Some(JobMatrix::Explicit(rows)) => {
            let mut instances = Vec::new();
            for typed in rows {
                let row = &super::matrix::texts(typed)?;
                let entry = super::matrix::Entry::new(row.clone(), super::matrix::literals(typed));
                let stage = row
                    .get("stage")
                    .cloned()
                    .unwrap_or_else(|| default_stage.clone());

                let base_name_for_instance = if let Some(name) = row.get("job_name") {
                    name.clone()
                } else {
                    base_clean_name.clone()
                };

                let suffix = if let Some(s) = row.get("job_name_suffix").map(|s| s.as_str()) {
                    if s.is_empty() {
                        String::new()
                    } else {
                        format!("-{}", s)
                    }
                } else {
                    let mut sorted_values: Vec<_> = row
                        .iter()
                        .filter(|(k, _)| {
                            k.as_str() != "stage"
                                && k.as_str() != "job_name"
                                && k.as_str() != "job_name_suffix"
                        })
                        .map(|(_, v)| v)
                        .collect();
                    sorted_values.sort();

                    if sorted_values.is_empty() {
                        String::new()
                    } else {
                        let sorted_values_str: Vec<&str> =
                            sorted_values.iter().map(|s| s.as_str()).collect();
                        format!("-{}", sorted_values_str.join("-"))
                    }
                };

                let instance_id = if should_prefix(&stage, wf_config) {
                    format!(
                        "{}{}{}{}",
                        stage, wf_config.stage_prefix_separator, base_name_for_instance, suffix
                    )
                } else {
                    format!("{}{}", base_name_for_instance, suffix)
                };

                let substituted_job =
                    super::matrix::substitute(job, &entry).with_context(|| {
                        format!(
                            "job `{job_id}`, matrix entry {}",
                            super::matrix::describe(row)
                        )
                    })?;

                instances.push(ConcreteJob {
                    job_id: job_id.to_string(),
                    instance_id,
                    stage,
                    matrix_values: row.clone(),
                    job: substituted_job,
                });
            }
            Ok(instances)
        }
        Some(matrix @ (JobMatrix::Dimensions(_) | JobMatrix::Filtered { .. })) => {
            let (dims, exclude) = matrix.dimensions().expect("a matrix of dimensions");
            let mut dimensions: Vec<(String, Vec<String>)> = Vec::new();
            for (key, values) in dims {
                dimensions.push((key.clone(), values.iter().map(MatrixScalar::text).collect()));
            }
            dimensions.sort_by(|a, b| a.0.cmp(&b.0));

            let mut combinations = cartesian_product(&dimensions);
            // An `exclude` entry drops each combination it matches (#457).
            combinations.retain(|combination| !matrix.excludes(combination));
            if combinations.is_empty() && !exclude.is_empty() {
                anyhow::bail!(
                    "job `{job_id}`: its matrix's `exclude` entries exclude every combination"
                );
            }

            let mut instances = Vec::new();
            for combination in combinations {
                let matrix_values: BTreeMap<String, String> =
                    combination.clone().into_iter().collect();
                let stage = matrix_values
                    .get("stage")
                    .cloned()
                    .unwrap_or_else(|| default_stage.clone());

                let base_name_for_instance = if let Some(name) = matrix_values.get("job_name") {
                    name.clone()
                } else {
                    base_clean_name.clone()
                };

                let suffix = if let Some(s) =
                    matrix_values.get("job_name_suffix").map(|s| s.as_str())
                {
                    if s.is_empty() {
                        String::new()
                    } else {
                        format!("-{}", s)
                    }
                } else {
                    let suffix_values: Vec<_> = combination
                        .iter()
                        .filter(|(k, _)| k != "stage" && k != "job_name" && k != "job_name_suffix")
                        .map(|(_, v)| v.as_str())
                        .collect();

                    if suffix_values.is_empty() {
                        String::new()
                    } else {
                        format!("-{}", suffix_values.join("-"))
                    }
                };

                let instance_id = if should_prefix(&stage, wf_config) {
                    format!(
                        "{}{}{}{}",
                        stage, wf_config.stage_prefix_separator, base_name_for_instance, suffix
                    )
                } else {
                    format!("{}{}", base_name_for_instance, suffix)
                };

                let typed: BTreeMap<String, MatrixScalar> = matrix_values
                    .iter()
                    .map(|(key, text)| {
                        let value = dims[key]
                            .iter()
                            .find(|value| &value.text() == text)
                            .cloned()
                            .unwrap_or_else(|| MatrixScalar::Text(text.clone()));
                        (key.clone(), value)
                    })
                    .collect();
                super::matrix::texts(&typed)?;
                let entry = super::matrix::Entry::new(
                    matrix_values.clone(),
                    super::matrix::literals(&typed),
                );
                // Settings go on before substitution, so a `${{ matrix.* }}` in an entry's
                // `circleci:` value gets the instance's value too.
                let mut with_settings = job.clone();
                super::matrix_settings::apply(
                    job_id,
                    &mut with_settings,
                    matrix.settings(),
                    &matrix_values,
                )?;
                let substituted_job = super::matrix::substitute(&with_settings, &entry)
                    .with_context(|| {
                        format!(
                            "job `{job_id}`, matrix entry {}",
                            super::matrix::describe(&matrix_values)
                        )
                    })?;

                instances.push(ConcreteJob {
                    job_id: job_id.to_string(),
                    instance_id,
                    stage,
                    matrix_values,
                    job: substituted_job,
                });
            }

            Ok(instances)
        }
    }
}

/// The instances a `needs` entry names: the instance with that id, or every instance of that job.
/// With stage prefixing, the instances in `dependent`'s own stage win when there are any.
fn resolve_need(
    jobs: &BTreeMap<String, ConcreteJob>,
    dependent: &ConcreteJob,
    needed: &str,
    prefixed: bool,
) -> Vec<String> {
    if jobs.contains_key(needed) {
        return vec![needed.to_string()];
    }
    let all: Vec<(&String, &ConcreteJob)> = jobs
        .iter()
        .filter(|(_, candidate)| candidate.job_id == needed)
        .collect();
    let same_stage: Vec<&String> = all
        .iter()
        .filter(|(_, candidate)| prefixed && candidate.stage == dependent.stage)
        .map(|(id, _)| *id)
        .collect();
    if same_stage.is_empty() {
        all.into_iter().map(|(id, _)| id.clone()).collect()
    } else {
        same_stage.into_iter().cloned().collect()
    }
}

/// The id a job without a `matrix:` is generated as: its name after any `/`, after its stage
/// when the workflow prefixes stages.
pub(crate) fn unsplit_id(job_id: &str, job: &Job, wf_config: &WorkflowConfig) -> String {
    let stage = job.stage.clone().unwrap_or_else(|| "default".to_string());
    let base = job_id
        .split('/')
        .next_back()
        .unwrap_or(job_id)
        .replace('/', "_");
    if should_prefix(&stage, wf_config) {
        format!("{stage}{}{base}", wf_config.stage_prefix_separator)
    } else {
        base
    }
}

fn should_prefix(stage: &str, config: &WorkflowConfig) -> bool {
    if stage == "default" {
        config.default_stage_prefix
    } else {
        config.stage_prefix
    }
}

/// Generate cartesian product of matrix dimensions
fn cartesian_product(dimensions: &[(String, Vec<String>)]) -> Vec<Vec<(String, String)>> {
    if dimensions.is_empty() {
        return vec![vec![]];
    }

    let (key, values) = &dimensions[0];
    let rest = cartesian_product(&dimensions[1..]);

    let mut result = Vec::new();
    for value in values {
        for combo in &rest {
            let mut new_combo = vec![(key.clone(), value.clone())];
            new_combo.extend(combo.clone());
            result.push(new_combo);
        }
    }

    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_simple_job() -> Job {
        serde_yaml::from_str("{}").expect("an empty job parses")
    }

    #[test]
    fn test_single_job_no_dependencies() {
        let mut jobs = BTreeMap::new();
        jobs.insert("test".to_string(), create_simple_job());

        let config = CigenConfig {
            jobs,
            ..CigenConfig::default()
        };

        let dag = JobDAG::build(&config).unwrap();
        assert_eq!(dag.jobs().len(), 1);
        assert!(dag.jobs().contains_key("test"));
        assert!(!dag.has_cycles());
    }

    #[test]
    fn test_simple_dependency_chain() {
        let mut jobs = BTreeMap::new();
        jobs.insert("setup".to_string(), create_simple_job());

        let mut test = create_simple_job();
        test.needs = vec!["setup".to_string()];
        jobs.insert("test".to_string(), test);

        let mut deploy = create_simple_job();
        deploy.needs = vec!["test".to_string()];
        jobs.insert("deploy".to_string(), deploy);

        let config = CigenConfig {
            jobs,
            ..CigenConfig::default()
        };

        let dag = JobDAG::build(&config).unwrap();
        assert!(!dag.has_cycles());

        let sorted = dag.topological_sort().unwrap();
        let setup_pos = sorted.iter().position(|j| j == "setup").unwrap();
        let test_pos = sorted.iter().position(|j| j == "test").unwrap();
        let deploy_pos = sorted.iter().position(|j| j == "deploy").unwrap();

        assert!(setup_pos < test_pos);
        assert!(test_pos < deploy_pos);
    }

    #[test]
    fn test_matrix_expansion_dimensions() {
        let mut job = create_simple_job();
        job.matrix = Some(JobMatrix::Dimensions(BTreeMap::from([
            ("ruby".to_string(), vec!["3.2".into(), "3.3".into()]),
            ("arch".to_string(), vec!["amd64".into(), "arm64".into()]),
        ])));

        let instances = expand_matrix_job("test", &job, &WorkflowConfig::default()).unwrap();
        assert_eq!(instances.len(), 4);

        // Check instance IDs are unique and follow pattern
        // Note: dimensions are sorted alphabetically (arch before ruby)
        let ids: Vec<_> = instances.iter().map(|i| &i.instance_id).collect();
        assert!(ids.contains(&&"test-amd64-3.2".to_string()));
        assert!(ids.contains(&&"test-amd64-3.3".to_string()));
        assert!(ids.contains(&&"test-arm64-3.2".to_string()));
        assert!(ids.contains(&&"test-arm64-3.3".to_string()));
    }

    #[test]
    fn test_matrix_expansion_explicit() {
        let mut job = create_simple_job();
        job.matrix = Some(JobMatrix::Explicit(vec![
            BTreeMap::from([("env".to_string(), "production".into())]),
            BTreeMap::from([("env".to_string(), "staging".into())]),
        ]));

        let instances = expand_matrix_job("test", &job, &WorkflowConfig::default()).unwrap();
        assert_eq!(instances.len(), 2);

        let ids: Vec<_> = instances.iter().map(|i| &i.instance_id).collect();
        assert!(ids.contains(&&"test-production".to_string()));
        assert!(ids.contains(&&"test-staging".to_string()));
    }

    #[test]
    fn test_matrix_job_dependencies() {
        let setup = create_simple_job();
        let mut test = create_simple_job();
        test.needs = vec!["setup".to_string()];
        test.matrix = Some(JobMatrix::Dimensions(BTreeMap::from([(
            "ruby".to_string(),
            vec!["3.2".into(), "3.3".into()],
        )])));

        let mut jobs = BTreeMap::new();
        jobs.insert("setup".to_string(), setup);
        jobs.insert("test".to_string(), test);

        let config = CigenConfig {
            jobs,
            ..CigenConfig::default()
        };

        let dag = JobDAG::build(&config).unwrap();

        // Should have 3 instances: setup, test-3_2, test-3_3 (dots aren't allowed in job names)
        assert_eq!(dag.jobs().len(), 3);

        // Both test instances should depend on setup
        let test_32_deps = dag.get_dependencies("test-3_2");
        let test_33_deps = dag.get_dependencies("test-3_3");

        assert_eq!(test_32_deps, vec!["setup"]);
        assert_eq!(test_33_deps, vec!["setup"]);
    }

    #[test]
    fn test_circular_dependency() {
        let mut job_a = create_simple_job();
        job_a.needs = vec!["b".to_string()];

        let mut job_b = create_simple_job();
        job_b.needs = vec!["c".to_string()];

        let mut job_c = create_simple_job();
        job_c.needs = vec!["a".to_string()];

        let mut jobs = BTreeMap::new();
        jobs.insert("a".to_string(), job_a);
        jobs.insert("b".to_string(), job_b);
        jobs.insert("c".to_string(), job_c);

        let config = CigenConfig {
            jobs,
            ..CigenConfig::default()
        };

        let result = JobDAG::build(&config);
        assert!(result.is_err());
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("Circular dependencies")
        );
    }

    #[test]
    fn test_unknown_dependency() {
        let mut job = create_simple_job();
        job.needs = vec!["nonexistent".to_string()];

        let mut jobs = BTreeMap::new();
        jobs.insert("test".to_string(), job);

        let config = CigenConfig {
            jobs,
            ..CigenConfig::default()
        };

        let result = JobDAG::build(&config);
        assert!(result.is_err());
        assert!(
            result
                .unwrap_err()
                .to_string()
                .contains("no matching job instance exists")
        );
    }

    #[test]
    fn test_cartesian_product() {
        let dimensions = vec![
            ("ruby".to_string(), vec!["3.2".into(), "3.3".into()]),
            ("arch".to_string(), vec!["amd64".into(), "arm64".into()]),
        ];

        let result = cartesian_product(&dimensions);
        assert_eq!(result.len(), 4);

        // Check all combinations exist
        let contains_combo = |ruby: &str, arch: &str| {
            result.iter().any(|combo| {
                combo.contains(&("ruby".to_string(), ruby.to_string()))
                    && combo.contains(&("arch".to_string(), arch.to_string()))
            })
        };

        assert!(contains_combo("3.2", "amd64"));
        assert!(contains_combo("3.2", "arm64"));
        assert!(contains_combo("3.3", "amd64"));
        assert!(contains_combo("3.3", "arm64"));
    }
}

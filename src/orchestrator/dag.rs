use anyhow::{Result, bail};
use petgraph::algo::{is_cyclic_directed, toposort};
use petgraph::graph::{DiGraph, NodeIndex};
use std::collections::{BTreeMap, BTreeSet};

use crate::schema::{CigenConfig, Job, JobMatrix, WorkflowConfig};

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

        // 1. Expand matrix jobs into concrete instances
        for (job_id, job) in &config.jobs {
            // Find workflow config
            let workflow_name = job.workflow.as_deref().unwrap_or("main");
            let workflow_config = config.workflows.get(workflow_name);
            let default_config = WorkflowConfig::default();
            let wf_config = workflow_config.unwrap_or(&default_config);

            let instances = expand_matrix_job(job_id, job, wf_config)?;

            for instance in instances {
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

            // 2a. Explicit Dependencies
            for needed_job_id in &concrete_job.job.needs {
                let mut found_match = false;
                for (candidate_id, candidate) in &jobs {
                    // Match exact instance ID
                    if candidate_id == needed_job_id {
                        new_needs.insert(candidate_id.clone());
                        graph.update_edge(node_map[candidate_id], dependent_node, ());
                        found_match = true;
                        continue;
                    }

                    // Match base job ID (scoped to same stage if prefixing active)
                    if &candidate.job_id == needed_job_id {
                        if should_prefix(&concrete_job.stage, wf_config)
                            && should_prefix(&candidate.stage, wf_config)
                        {
                            if concrete_job.stage == candidate.stage {
                                new_needs.insert(candidate_id.clone());
                                graph.update_edge(node_map[candidate_id], dependent_node, ());
                                found_match = true;
                            }
                        } else {
                            // Global match (e.g. no stage prefixing)
                            new_needs.insert(candidate_id.clone());
                            graph.update_edge(node_map[candidate_id], dependent_node, ());
                            found_match = true;
                        }
                    }
                }
                if !found_match {
                    bail!(
                        "Job '{}' depends on '{}', but no matching job instance exists",
                        instance_id,
                        needed_job_id
                    );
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
            let instance_id = if should_prefix(&stage, wf_config) {
                format!(
                    "{}{}{}",
                    stage, wf_config.stage_prefix_separator, base_clean_name
                )
            } else {
                base_clean_name.clone()
            };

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
            for row in rows {
                let stage = row
                    .get("stage")
                    .cloned()
                    .unwrap_or_else(|| default_stage.clone());

                let base_name_for_instance = if let Some(name) = row.get("job_name") {
                    name.clone()
                } else {
                    base_clean_name.clone()
                };

                let suffix = if let Some(s) = row
                    .get("job_name_suffix")
                    .map(|s| s.as_str())
                    .or_else(|| job.extra.get("job_name_suffix").and_then(|v| v.as_str()))
                {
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

                let mut substituted_job = job.clone();
                for need in substituted_job.needs.iter_mut() {
                    *need = substitute_matrix_in_string(need, row);
                }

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
        Some(JobMatrix::Dimensions(dims)) => {
            let mut dimensions: Vec<(String, Vec<String>)> = Vec::new();
            for (key, values) in dims {
                dimensions.push((key.clone(), values.clone()));
            }
            dimensions.sort_by(|a, b| a.0.cmp(&b.0));

            let combinations = cartesian_product(&dimensions);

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

                let suffix = if let Some(s) = matrix_values
                    .get("job_name_suffix")
                    .map(|s| s.as_str())
                    .or_else(|| job.extra.get("job_name_suffix").and_then(|v| v.as_str()))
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

                let mut substituted_job = job.clone();
                for need in substituted_job.needs.iter_mut() {
                    *need = substitute_matrix_in_string(need, &matrix_values);
                }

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

fn should_prefix(stage: &str, config: &WorkflowConfig) -> bool {
    if stage == "default" {
        config.default_stage_prefix
    } else {
        config.stage_prefix
    }
}

/// Perform matrix variable substitution in a string.
fn substitute_matrix_in_string(input: &str, matrix: &BTreeMap<String, String>) -> String {
    let mut result = input.to_string();
    for (key, value) in matrix {
        let pattern = format!("${{{{ matrix.{} }}}}", key);
        result = result.replace(&pattern, value);
    }
    result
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
        Job {
            needs: vec![],
            matrix: None, // Updated for Option<JobMatrix>
            packages: vec![],
            services: vec![],
            environment: BTreeMap::new(),
            checkout: None,
            steps: vec![],
            source_files: vec![],
            skip_if: None,
            trigger: None,
            image: "ubuntu-latest".to_string(),
            runner: None,
            artifacts: vec![],
            extra: BTreeMap::new(),
            workflow: None,
            stage: None,
        }
    }

    #[test]
    fn test_single_job_no_dependencies() {
        let mut jobs = BTreeMap::new();
        jobs.insert("test".to_string(), create_simple_job());

        let config = CigenConfig {
            project: None,
            providers: vec![],
            packages: vec![],
            source_file_groups: BTreeMap::new(),
            jobs,
            commands: BTreeMap::new(),
            caches: BTreeMap::new(),
            runners: BTreeMap::new(),
            provider_config: BTreeMap::new(),
            workflows: BTreeMap::new(),
            raw: Default::default(),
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
            project: None,
            providers: vec![],
            packages: vec![],
            source_file_groups: BTreeMap::new(),
            jobs,
            commands: BTreeMap::new(),
            caches: BTreeMap::new(),
            runners: BTreeMap::new(),
            provider_config: BTreeMap::new(),
            workflows: BTreeMap::new(),
            raw: Default::default(),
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
            (
                "ruby".to_string(),
                vec!["3.2".to_string(), "3.3".to_string()],
            ),
            (
                "arch".to_string(),
                vec!["amd64".to_string(), "arm64".to_string()],
            ),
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
            BTreeMap::from([("env".to_string(), "production".to_string())]),
            BTreeMap::from([("env".to_string(), "staging".to_string())]),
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
            vec!["3.2".to_string(), "3.3".to_string()],
        )])));

        let mut jobs = BTreeMap::new();
        jobs.insert("setup".to_string(), setup);
        jobs.insert("test".to_string(), test);

        let config = CigenConfig {
            project: None,
            providers: vec![],
            packages: vec![],
            source_file_groups: BTreeMap::new(),
            jobs,
            commands: BTreeMap::new(),
            caches: BTreeMap::new(),
            runners: BTreeMap::new(),
            provider_config: BTreeMap::new(),
            workflows: BTreeMap::new(),
            raw: Default::default(),
        };

        let dag = JobDAG::build(&config).unwrap();

        // Should have 3 instances: setup, test-3.2, test-3.3
        assert_eq!(dag.jobs().len(), 3);

        // Both test instances should depend on setup
        let test_32_deps = dag.get_dependencies("test-3.2");
        let test_33_deps = dag.get_dependencies("test-3.3");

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
            project: None,
            providers: vec![],
            packages: vec![],
            source_file_groups: BTreeMap::new(),
            jobs,
            commands: BTreeMap::new(),
            caches: BTreeMap::new(),
            runners: BTreeMap::new(),
            provider_config: BTreeMap::new(),
            workflows: BTreeMap::new(),
            raw: Default::default(),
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
            project: None,
            providers: vec![],
            packages: vec![],
            source_file_groups: BTreeMap::new(),
            jobs,
            commands: BTreeMap::new(),
            caches: BTreeMap::new(),
            runners: BTreeMap::new(),
            provider_config: BTreeMap::new(),
            workflows: BTreeMap::new(),
            raw: Default::default(),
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
            (
                "ruby".to_string(),
                vec!["3.2".to_string(), "3.3".to_string()],
            ),
            (
                "arch".to_string(),
                vec!["amd64".to_string(), "arm64".to_string()],
            ),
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

/// End-to-end test of the orchestrator workflow
use cigen::orchestrator::WorkflowOrchestrator;
use std::path::PathBuf;

#[tokio::test]
async fn test_orchestrator_with_minimal_config() {
    // Create a minimal config
    let yaml = r#"
provider: github
workflows:
  ci:
    jobs:
      test:
        steps:
          - run: bundle exec rspec
"#;

    let config = cigen::config::from_str(yaml).expect("Failed to parse config");

    // Create orchestrator pointing to the built plugin
    let plugin_dir = built_dir();

    // Check if the plugin binary exists
    let plugin_path = plugin_dir.join(cigen::plugin::provider_binary("github"));
    if !plugin_path.exists() {
        eprintln!(
            "Plugin binary not found at: {}. Build with 'cargo build' first.",
            plugin_path.display()
        );
        return; // Skip test if plugin not built
    }

    let mut orchestrator = WorkflowOrchestrator::new(plugin_dir);

    // Execute the workflow with github provider
    let result = orchestrator
        .execute(config, "cigen.yml", std::path::Path::new("."), ".")
        .await
        .expect("Failed to execute workflow");

    // Verify we got output files
    assert!(
        !result.files.is_empty(),
        "Expected at least one output file"
    );
    assert!(
        result.files.contains_key(".github/workflows/ci.yml"),
        "Expected GitHub Actions workflow file"
    );

    // Verify the content looks reasonable
    let workflow = &result.files[".github/workflows/ci.yml"];
    assert!(workflow.contains("name: CI"), "Expected workflow name");
    assert!(workflow.contains("jobs:"), "Expected jobs section");
    assert!(
        workflow.contains("bundle exec rspec"),
        "Expected test command"
    );

    println!("Generated workflow:\n{workflow}");
}

#[tokio::test]
async fn test_orchestrator_with_matrix_config() {
    let yaml = r#"
provider: github
workflows:
  ci:
    jobs:
      test:
        matrix:
          ruby:
            - "3.2"
            - "3.3"
        steps:
          - run: bundle exec rspec
"#;

    let config = cigen::config::from_str(yaml).expect("Failed to parse config");

    let plugin_dir = built_dir();
    let plugin_path = plugin_dir.join(cigen::plugin::provider_binary("github"));

    if !plugin_path.exists() {
        eprintln!("Plugin binary not found. Build with 'cargo build' first. Skipping test.");
        return;
    }

    let mut orchestrator = WorkflowOrchestrator::new(plugin_dir);

    let result = orchestrator
        .execute(config, "cigen.yml", std::path::Path::new("."), ".")
        .await
        .expect("Failed to execute workflow");

    let workflow = &result.files[".github/workflows/ci.yml"];

    // The DAG expands the matrix, but for now the plugin generates based on the original schema
    // So we should still see the test job
    assert!(workflow.contains("jobs:"), "Expected jobs section");

    println!("Generated workflow with matrix:\n{workflow}");
}

/// Where cargo built cigen, and the providers beside it: `target/debug`, or under
/// `CARGO_TARGET_DIR` when that's set (as `scripts/on-dev` sets it).
fn built_dir() -> PathBuf {
    let cigen = PathBuf::from(env!("CARGO_BIN_EXE_cigen"));
    cigen
        .parent()
        .expect("cigen is in a directory")
        .to_path_buf()
}

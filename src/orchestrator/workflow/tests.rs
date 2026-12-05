use super::*;

#[test]
fn test_merge_fragments_replace() {
    let fragments = vec![
        FileFragment {
            path: "output.yml".to_string(),
            content: "version: 1".to_string(),
            merge_strategy: MergeStrategy::Replace,
        },
        FileFragment {
            path: "output.yml".to_string(),
            content: "version: 2".to_string(),
            merge_strategy: MergeStrategy::Replace,
        },
    ];

    let files = merge_fragments(fragments).unwrap();
    assert_eq!(files.get("output.yml").unwrap(), "version: 2");
}

#[test]
fn test_merge_fragments_append() {
    let fragments = vec![
        FileFragment {
            path: "output.txt".to_string(),
            content: "line 1\n".to_string(),
            merge_strategy: MergeStrategy::Append,
        },
        FileFragment {
            path: "output.txt".to_string(),
            content: "line 2\n".to_string(),
            merge_strategy: MergeStrategy::Append,
        },
    ];

    let files = merge_fragments(fragments).unwrap();
    assert_eq!(files.get("output.txt").unwrap(), "line 1\nline 2\n");
}

#[test]
fn test_detect_providers() {
    let config = CigenConfig {
        providers: vec!["github".to_string(), "circleci".to_string()],
        ..CigenConfig::default()
    };

    let orchestrator = WorkflowOrchestrator::new(PathBuf::from("plugins"));
    let providers = orchestrator.detect_providers(&config).unwrap();

    assert_eq!(providers, vec!["github", "circleci"]);
}

#[test]
fn test_detect_providers_requires_a_provider() {
    let config = CigenConfig::default();

    let orchestrator = WorkflowOrchestrator::new(PathBuf::from("plugins"));
    let error = orchestrator.detect_providers(&config).unwrap_err();

    assert!(error.to_string().contains("No CI provider configured"));
}

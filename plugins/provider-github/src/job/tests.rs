use super::*;

fn job_with_sources(id: &str, sources: &[&str]) -> JobDefinition {
    JobDefinition {
        id: id.to_string(),
        image: "rust:latest".to_string(),
        source_files: sources.iter().map(|s| s.to_string()).collect(),
        ..Default::default()
    }
}

#[test]
fn builder_job_does_not_receive_download_step() {
    let job = job_with_sources("build_cigen", &[]);
    let commands = Default::default();
    let context = Context {
        commands: &commands,
        services: Mapping::new(),
        workflow_defaults: Mapping::new(),
        config_file: "cigen.yml".into(),
        config_flag: String::new(),
        install: crate::context::Install::Job("build_cigen".into()),
        workflow_working_directory: false,
        pass_store: None,
    };
    let rendered = render_job(&job, &context, Some("build_cigen"), None).unwrap();

    let steps_key = Value::String("steps".into());
    let step_values: Vec<Value> = rendered
        .get(&steps_key)
        .and_then(Value::as_sequence)
        .cloned()
        .unwrap_or_default();

    let name_key = Value::String("name".into());
    let names: Vec<String> = step_values
        .iter()
        .filter_map(Value::as_mapping)
        .filter_map(|mapping| mapping.get(&name_key))
        .filter_map(Value::as_str)
        .map(str::to_string)
        .collect();

    assert!(names.contains(&"Checkout repository".to_string()));
    assert!(
        !names
            .iter()
            .any(|name| name == "Download cigen binary" || name == "Prepare cigen binary")
    );
}

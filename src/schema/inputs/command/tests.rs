use super::super::InputList;

fn parse(yaml: &str) -> Result<InputList, String> {
    serde_yaml::from_str::<InputList>(yaml).map_err(|error| error.to_string())
}

fn refused(yaml: &str, expected: &str) {
    let error = parse(yaml).expect_err(yaml);
    assert!(error.contains(expected), "{yaml}: {error}");
}

#[test]
fn a_list_takes_globs_and_command_inputs() {
    let list = parse(
        "['src/**', { command: date -u +%F, name: TODAY }, { command: 'gh release view', timeout: 10 }]",
    )
    .unwrap();
    assert_eq!(list.include, ["src/**"]);
    assert_eq!(list.commands.len(), 2);
    assert_eq!(list.commands[0].command, "date -u +%F");
    assert_eq!(list.commands[0].name.as_deref(), Some("TODAY"));
    assert_eq!(list.commands[0].timeout_secs(), 5);
    assert_eq!(list.commands[1].timeout_secs(), 10);
    assert!(!parse("[{ command: date }]").unwrap().is_empty());
    let included = parse("{ include: ['**', { command: date }], exclude: [docs/**] }").unwrap();
    assert_eq!(included.commands.len(), 1);
    let alone = parse("{ command: date }").unwrap();
    assert_eq!(alone.commands.len(), 1);
}

/// A job's definition is hashed, so a list with no command input serializes as before, and one
/// with them names each command's text, name and timeout.
#[test]
fn command_inputs_serialize_into_the_definition() {
    let list = parse("['src/**', { command: date, name: TODAY, timeout: 9 }]").unwrap();
    assert_eq!(
        serde_json::to_string(&list).unwrap(),
        r#"["src/**",{"command":"date","name":"TODAY","timeout":9}]"#
    );
}

#[test]
fn each_refused_form_is_an_error() {
    refused("[{ command: '' }]", "`command` is empty");
    refused("[{ command: '   ' }]", "`command` is empty");
    refused("[{ command: 'echo ${{ github.sha }}' }]", "holds `${{`");
    refused(
        "[{ command: 'echo << pipeline.git.branch >>' }]",
        "CircleCI `<< … >>` value",
    );
    refused(
        "[{ command: 'echo <<parameters.x>>' }]",
        "CircleCI `<< … >>` value",
    );
    refused("[{ command: date, timeout: 0 }]", "from 1 to 60");
    refused("[{ command: date, timeout: 61 }]", "from 1 to 60");
    refused("[{ command: date, timeout: 1.5 }]", "from 1 to 60");
    refused("[{ command: date, timeout: soon }]", "from 1 to 60");
    refused(
        "[{ command: date, name: 1ABC }]",
        "environment variable's name",
    );
    refused(
        "[{ command: date, name: A-B }]",
        "environment variable's name",
    );
    refused(
        "[{ command: date, name: CIGEN_X }]",
        "can't start with `CIGEN_`",
    );
    refused(
        "[{ command: date, name: github_x }]",
        "can't start with `GITHUB_`",
    );
    // The names GitHub's runner won't set through `$GITHUB_ENV`.
    refused(
        "[{ command: date, name: RUNNER_TEMP }]",
        "can't start with `RUNNER_`",
    );
    refused(
        "[{ command: date, name: NODE_OPTIONS }]",
        "can't be `NODE_OPTIONS`",
    );
    refused(
        "[{ command: date, name: node_options }]",
        "can't be `NODE_OPTIONS`",
    );
    refused("[{ command: date, name: CI }]", "can't be `CI`");
    // A name that changes what a later command runs or where it looks, which a step's own
    // `$GITHUB_ENV` line may not set to a value cigen can't read either.
    for name in [
        "PATH",
        "CDPATH",
        "BASH_ENV",
        "ENV",
        "GITHUB_ENV",
        "LD_PRELOAD",
        "LD_LIBRARY_PATH",
        "PYTHONPATH",
        "RUBYLIB",
        "PERL5LIB",
        "NODE_PATH",
        "GIT_EXEC_PATH",
        "CC",
        "CXX",
        "RUSTC_WRAPPER",
        "RUSTFLAGS",
        "path",
    ] {
        let config = format!("[{{ command: date, name: {name} }}]");
        let message = parse(&config).expect_err(name);
        assert!(
            message.contains("can't be") || message.contains("can't start with"),
            "{name}: {message}"
        );
    }
    parse("[{ command: date, name: RELEASE_TAG }]").unwrap();
    refused(
        "[{ command: date, shell: sh }]",
        "isn't a key of a command input",
    );
    refused("[{ name: X }]", "needs `command`");
    refused("[{ command: [a] }]", "must be a string");
    refused("[3]", "isn't one");
}

/// A heredoc is shell, not a pipeline value.
#[test]
fn a_heredoc_is_not_a_pipeline_value() {
    parse("[{ command: 'cat <<EOF >> out' }]").unwrap();
    parse("[{ command: 'cat <<EOF' }]").unwrap();
}

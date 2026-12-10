use super::{WHY, substituted, values};
use serde_json::json;

#[test]
fn a_literal_input_is_substituted() {
    let metadata =
        json!({"inputs": {"cmd": {"default": "sh tools/a.sh"}, "Tool": {"default": "echo"}}});
    let steps = json!([{"run": "${{ inputs.cmd }} && ${{ inputs['TOOL'] }} x", "if": "${{ inputs.flag == 'true' }}"}]);
    let found = substituted(&steps, &values(&metadata, None)).unwrap();
    assert_eq!(found[0]["run"], "sh tools/a.sh && echo x");
    // An expression outside `run:` is left as written.
    assert_eq!(found[0]["if"], "${{ inputs.flag == 'true' }}");
    // The call's value wins over the default, and an undeclared input is empty.
    let with = json!({"TOOL": 3, "cmd": "sh tools/b.sh"});
    let steps = json!([{"run": "${{ inputs.cmd }} ${{ inputs.tool }}${{ inputs.none }}"}]);
    let found = substituted(&steps, &values(&metadata, Some(&with))).unwrap();
    assert_eq!(found[0]["run"], "sh tools/b.sh 3");
    // An empty default is empty.
    let metadata = json!({"inputs": {"x": {"default": null}}});
    let steps = json!([{"run": "a${{ inputs.x }}b"}]);
    assert_eq!(
        substituted(&steps, &values(&metadata, None)).unwrap()[0]["run"],
        "ab"
    );
}

#[test]
fn a_run_with_an_unknown_input_refuses() {
    let metadata = json!({"inputs": {"cmd": {"default": "${{ github.workspace }}/a.sh"}}});
    for run in [
        "${{ inputs.cmd }}",
        "${{ inputs.x || 'sh a.sh' }}",
        "${{ format('{0}', inputs.y) }}",
    ] {
        let steps = json!([{"run": run}]);
        assert_eq!(
            substituted(&steps, &values(&metadata, None)),
            Err(WHY),
            "{run}"
        );
    }
    let with = json!({"cmd": "${{ matrix.tool }}"});
    let steps = json!([{"run": "${{ inputs.cmd }} run"}]);
    assert_eq!(
        substituted(&steps, &values(&json!({}), Some(&with))),
        Err(WHY)
    );
    // Passed on to a nested action, it's left for that action to judge.
    let steps = json!([{"uses": "./inner", "with": {"cmd": "${{ inputs.cmd }}"}}]);
    let found = substituted(&steps, &values(&json!({}), Some(&with))).unwrap();
    assert_eq!(found[0]["with"]["cmd"], "${{ inputs.cmd }}");
}

#[test]
fn an_expression_ends_as_the_runner_reads_it() {
    let metadata = json!({"inputs": {"cmd": {"default": "sh tools/a.sh"}}});
    let values = values(&metadata, None);
    // Across lines.
    let steps = json!([{"run": "${{\n  inputs.cmd\n}} x"}]);
    assert_eq!(
        substituted(&steps, &values).unwrap()[0]["run"],
        "sh tools/a.sh x"
    );
    // A `}}` inside a string doesn't end it, so the input inside is seen.
    let steps = json!([{"run": "${{ format('}}{0}', inputs.cmd) }}"}]);
    assert_eq!(substituted(&steps, &values), Err(WHY));
    // One never closed runs to the end.
    let steps = json!([{"run": "echo ${{ inputs.cmd"}]);
    assert_eq!(substituted(&steps, &values), Err(WHY));
    // Two on a line, and text after them.
    let steps = json!([{"run": "${{ inputs.cmd }}; ${{ inputs['cmd'] }} y"}]);
    assert_eq!(
        substituted(&steps, &values).unwrap()[0]["run"],
        "sh tools/a.sh; sh tools/a.sh y"
    );
}

#[test]
fn an_unknown_input_refuses_where_it_reaches_a_command() {
    let with = json!({"name": "${{ vars.NAME }}"});
    let values = values(&json!({}), Some(&with));
    let unknown = "tools/${{ inputs.name }}.sh";
    for step in [
        json!({"run": "sh \"$SCRIPT\"", "env": {"SCRIPT": unknown}}),
        json!({"run": "sh \"${SCRIPT}\"", "env": {"SCRIPT": unknown}}),
        json!({"run": "sh ${{ env.SCRIPT }}", "env": {"SCRIPT": unknown}}),
        json!({"run": "x", "shell": format!("sh {unknown} {{0}}")}),
    ] {
        assert_eq!(substituted(&json!([step]), &values), Err(WHY), "{step}");
    }
    // A `run:` that reads it only once its own input is in.
    let given = json!({"name": "${{ vars.NAME }}", "cmd": "sh \"$SCRIPT\""});
    let steps = json!([{"run": "${{ inputs.cmd }}", "env": {"SCRIPT": unknown}}]);
    assert_eq!(
        substituted(&steps, &super::values(&json!({}), Some(&given))),
        Err(WHY)
    );
    // A file a program may run, read by a script the step runs or by a nested action.
    for step in [
        json!({"run": "sh tools/b.sh", "env": {"SCRIPT": unknown}}),
        json!({"uses": "./inner", "env": {"SCRIPT": unknown}}),
    ] {
        assert_eq!(substituted(&json!([step]), &values), Err(WHY), "{step}");
    }
    // A token, on either kind of step, is left as written.
    for step in [
        json!({"run": "gh pr list", "env": {"GH_TOKEN": "${{ inputs.name }}"}}),
        json!({"uses": "./inner", "env": {"GH_TOKEN": "${{ inputs.name }}"}}),
    ] {
        let found = substituted(&json!([step]), &values).unwrap();
        assert_eq!(found[0]["env"]["GH_TOKEN"], "${{ inputs.name }}");
    }
    // A name the `run:` doesn't read, or reads under a longer one, holding no file.
    let bare = "${{ inputs.name }}";
    for run in ["gh pr list", "echo $SCRIPTS"] {
        let steps = json!([{"run": run, "env": {"SCRIPT": bare}}]);
        let found = substituted(&steps, &values).unwrap();
        assert_eq!(found[0]["env"]["SCRIPT"], bare);
    }
    // A literal input in `env:` or `shell:` is put in.
    let values = super::values(&json!({}), Some(&json!({"name": "a"})));
    let steps = json!([{"run": "sh \"$SCRIPT\"", "env": {"SCRIPT": unknown}, "shell": "bash"}]);
    assert_eq!(
        substituted(&steps, &values).unwrap()[0]["env"]["SCRIPT"],
        "tools/a.sh"
    );
}

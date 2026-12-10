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

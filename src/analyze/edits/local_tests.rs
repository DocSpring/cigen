use super::super::super::positions::Seg;
use super::super::super::rule::EditOp;
use super::super::{Edit, apply};
use super::Text;

const WORKFLOW: &str = "on: push\n# jobs follow\njobs:\n  first:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/setup-node@v4\n# a comment at column 0, inside a job\n      - run: |\n          echo one\n\n          echo two\n\n  second:\n    runs-on: ubuntu-latest\n    steps:\n      - uses: actions/setup-node@v4\n        with:\n          node-version: 20\n  third:\n    steps:\n      - run: echo\nenv:\n  A: b\n";

fn edit(op: EditOp, path: &[&str], value: Option<&str>) -> Edit {
    let segs: Vec<Seg> = path
        .iter()
        .map(|seg| {
            seg.parse()
                .map_or_else(|_| Seg::Key((*seg).to_string()), Seg::Index)
        })
        .collect();
    Edit {
        op,
        file: "ci.yml".into(),
        path: Vec::new(),
        value: value.map(|v| serde_yaml::Value::String(v.into())),
        before: None,
        segs,
    }
}

fn whole_diff(old: &str, new: &str) -> String {
    similar::TextDiff::from_lines(old, new)
        .unified_diff()
        .header("a/ci.yml", "b/ci.yml")
        .to_string()
}

#[test]
fn a_workflow_splits_at_its_jobs_and_joins_back() {
    let text = Text::new(WORKFLOW);
    let Text::Split(split) = &text else {
        panic!("not split: {text:?}")
    };
    let ids: Vec<&str> = split.jobs.iter().map(|(id, _)| id.as_str()).collect();
    assert_eq!(ids, ["first", "second", "third"]);
    assert_eq!(&*split.tail, "env:\n  A: b\n");
    assert_eq!(text.text(), WORKFLOW);
}

#[test]
fn an_edit_inside_a_job_gives_the_same_text_and_diff_as_a_whole_file_edit() {
    let edits = [
        edit(
            EditOp::Set,
            &["jobs", "first", "steps", "0", "with", "cache"],
            Some("npm"),
        ),
        edit(
            EditOp::Set,
            &["jobs", "second", "steps", "0", "with", "cache"],
            Some("npm"),
        ),
        edit(
            EditOp::Set,
            &["jobs", "third", "timeout-minutes"],
            Some("30"),
        ),
        edit(
            EditOp::Remove,
            &["jobs", "second", "steps", "0", "with", "node-version"],
            None,
        ),
        edit(
            EditOp::Set,
            &["jobs", "first", "steps", "1", "env", "A"],
            Some("b"),
        ),
    ];
    let original = Text::new(WORKFLOW);
    for edit in &edits {
        let whole = apply(WORKFLOW, edit, None)
            .unwrap()
            .expect("whole-file edit places");
        let mut local = original.clone();
        assert!(local.apply(edit, None).unwrap(), "{:?}", edit.segs);
        assert!(matches!(local, Text::Split(_)), "{:?}", edit.segs);
        assert_eq!(local.text(), whole, "{:?}", edit.segs);
        assert_eq!(
            local.diff(&original, "ci.yml"),
            whole_diff(WORKFLOW, &whole),
            "{:?}",
            edit.segs
        );
    }
}

#[test]
fn an_edit_outside_the_jobs_goes_through_the_whole_file() {
    let original = Text::new(WORKFLOW);
    let mut text = original.clone();
    let concurrency = edit(EditOp::Set, &["concurrency", "group"], Some("ci"));
    assert!(text.apply(&concurrency, None).unwrap());
    let whole = apply(WORKFLOW, &concurrency, None).unwrap().unwrap();
    assert_eq!(text.text(), whole);
    assert_eq!(text.diff(&original, "ci.yml"), whole_diff(WORKFLOW, &whole));
}

#[test]
fn a_file_whose_jobs_could_reach_each_other_is_never_split() {
    for text in [
        WORKFLOW
            .replace("node-version: 20", "node-version: &node 20")
            .replace(
                "    steps:\n      - run: echo",
                "    env:\n      N: *node\n    steps:\n      - run: echo",
            ),
        WORKFLOW.replace('\n', "\r\n"),
        "on: push\njobs: { a: { steps: [] } }\n".to_string(),
        "on: push\njobs:\n  a:\n    runs-on: x\n  b:\n    runs-on: y".to_string(),
    ] {
        let parsed = Text::new(&text);
        if let Text::Split(split) = &parsed {
            panic!("split: {:?}\n{text}", split.jobs);
        }
        assert_eq!(parsed.text(), text);
    }
}

#[test]
fn a_declined_edit_leaves_the_text_alone() {
    let flow = WORKFLOW.replace(
        "      - uses: actions/setup-node@v4\n        with:\n          node-version: 20\n",
        "      - { uses: actions/setup-node@v4 }\n",
    );
    let original = Text::new(&flow);
    assert!(matches!(original, Text::Split(_)));
    let mut text = original.clone();
    let set = edit(
        EditOp::Set,
        &["jobs", "second", "steps", "0", "with", "cache"],
        Some("npm"),
    );
    assert!(!text.apply(&set, None).unwrap());
    assert_eq!(text.text(), flow);
}

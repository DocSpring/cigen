use super::{Kind, Seg, index};

fn key(text: &str) -> Seg {
    Seg::Key(text.into())
}

#[test]
fn paths_find_keys_items_and_flow_collections() {
    let text = "on: push # comment\njobs:\n  test:\n    steps:\n      - uses: actions/checkout@v4\n      - run: make\n        with: { a: 1 }\n";
    let nodes = index(text).unwrap();
    let on = &nodes[&vec![key("on")]];
    assert_eq!((on.key_line, on.kind), (1, Kind::Scalar));
    let step = &nodes[&vec![key("jobs"), key("test"), key("steps"), Seg::Index(1)]];
    assert_eq!(
        (step.key_line, step.kind, step.flow),
        (6, Kind::Mapping, false)
    );
    let uses = &nodes[&vec![
        key("jobs"),
        key("test"),
        key("steps"),
        Seg::Index(0),
        key("uses"),
    ]];
    assert_eq!((uses.key_line, uses.key_col, uses.line), (5, 8, 5));
    let with = &nodes[&vec![
        key("jobs"),
        key("test"),
        key("steps"),
        Seg::Index(1),
        key("with"),
    ]];
    assert!(with.flow);
    assert_eq!(nodes[&Vec::new()].kind, Kind::Mapping);
}

#[test]
fn only_the_first_document_counts() {
    let nodes = index("a: 1\n---\nb: 2\n").unwrap();
    assert!(nodes.contains_key(&vec![key("a")]));
    assert!(!nodes.contains_key(&vec![key("b")]));
}

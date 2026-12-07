use super::{EditOp, all};

#[test]
fn every_rule_loads_and_names_its_file() {
    let rules = all().unwrap();
    assert!(rules.len() >= 4);
    let ids: Vec<&str> = rules.iter().map(|rule| rule.id.as_str()).collect();
    let mut sorted = ids.clone();
    sorted.sort();
    assert_eq!(ids, sorted);
    for rule in &rules {
        // Prose holds no templates, so the repository's text can't reach it.
        for text in [
            &rule.title,
            &rule.why,
            &rule.evidence.text,
            &rule.fix.prompt,
        ] {
            assert!(!text.contains("%{"), "{}", rule.id);
        }
        assert!(!rule.references.is_empty(), "{}", rule.id);
        for edit in &rule.fix.edits {
            assert_eq!(edit.op == EditOp::Set, edit.value.is_some(), "{}", rule.id);
        }
    }
}

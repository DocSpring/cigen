use super::{Credit, EditOp, all, check_credit};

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
        check_credit(&rule.id, &rule.credit).unwrap();
        for edit in &rule.fix.edits {
            assert_eq!(edit.op == EditOp::Set, edit.value.is_some(), "{}", rule.id);
        }
    }
}

#[test]
fn credit_needs_a_name_and_an_https_link() {
    let credit = |name: &str, url: &str| Credit {
        name: name.into(),
        url: url.into(),
        note: None,
    };
    assert!(check_credit("x.yml", &[]).is_ok());
    assert!(check_credit("x.yml", &[credit("Someone", "https://example.com/post")]).is_ok());
    for (name, url, says) in [
        ("", "https://example.com/post", "needs a `name`"),
        ("  ", "https://example.com/post", "needs a `name`"),
        (
            "Someone",
            "http://example.com/post",
            "needs an `https://` url",
        ),
        ("Someone", "https://", "needs an `https://` url"),
        ("Someone", "example.com", "needs an `https://` url"),
    ] {
        let error = check_credit("x.yml", &[credit(name, url)]).unwrap_err();
        assert!(
            error.to_string().contains(says),
            "{name:?} {url:?}: {error}"
        );
    }
}

#[test]
fn credit_reads_from_a_rule_file() {
    let text = "name: Someone\nurl: https://example.com/post\nnote: the idea\n";
    let credit: Credit = serde_yaml::from_str(text).unwrap();
    assert_eq!(credit.note.as_deref(), Some("the idea"));
    assert!(serde_yaml::from_str::<Credit>("name: x\nurl: https://e.com\nlink: y\n").is_err());
}

/// The docs' rules table lists every rule, and its Credit column names exactly the people the
/// rule credits, each linked to their post.
#[test]
fn the_docs_table_lists_each_rule_with_its_credit() {
    let docs = include_str!("../../docs/src/content/docs/analyze.md");
    for rule in all().unwrap() {
        let row = (docs.lines())
            .find(|line| line.starts_with(&format!("| `{}` ", rule.id)))
            .unwrap_or_else(|| panic!("{}: no row in the rules table", rule.id));
        let cell = row.trim_end_matches('|').rsplit('|').next().unwrap().trim();
        let wanted: Vec<String> = (rule.credit.iter())
            .map(|credit| format!("[{}]({})", credit.name, credit.url))
            .collect();
        assert_eq!(cell, wanted.join(", "), "{}", rule.id);
    }
}

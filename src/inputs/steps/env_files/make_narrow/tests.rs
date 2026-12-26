use super::narrowed;
use std::collections::BTreeSet;

fn goals(names: &[&str]) -> BTreeSet<String> {
    names.iter().map(|name| (*name).to_string()).collect()
}

fn read(text: &str, names: &[&str]) -> Option<String> {
    narrowed(text, &goals(names))
}

#[test]
fn unreached_recipes_are_left_out() {
    let text = "a: c\n\techo a\nc:\n\techo c\nb:\n\techo b\n";
    assert_eq!(
        read(text, &["a"]).as_deref(),
        Some("a: c\n\techo a\nc:\n\techo c\nb:\n")
    );
    assert_eq!(
        read(text, &["b"]).as_deref(),
        Some("a: c\n\nc:\n\nb:\n\techo b")
    );
}

#[test]
fn headers_and_assignments_stay() {
    let text = "V := $(shell x)\n.PHONY: a b\na:\n\techo a\nb:\n\techo b\n";
    let read = read(text, &["a"]).unwrap();
    assert!(read.contains("V := $(shell x)") && read.contains(".PHONY: a b"));
    assert!(!read.contains("echo b"));
}

#[test]
fn a_dotted_plain_target_is_no_suffix_rule() {
    let text = ".venv:\n\tpython -m venv .venv\na: .venv\n\techo a\nb:\n\techo b\n";
    assert!(read(text, &["a"]).unwrap().contains("python -m venv"));
    assert_eq!(read(".c.o:\n\tcc\na:\n\techo a\n", &["a"]), None);
    assert_eq!(read(".sh:\n\tcp\na:\n\techo a\n", &["a"]), None);
}

#[test]
fn values_used_once_expand_prerequisites() {
    let text = "B = b\na: $(B)\n\techo a\nb:\n\techo b\n";
    assert!(read(text, &["a"]).unwrap().contains("echo b"));
    let twice = "B = b\nB := c\na: $(B)\n\techo a\nb:\n\techo b\nc:\n\techo c\n";
    assert_eq!(read(twice, &["a"]), None);
    let unused = "B ?= b\na:\n\techo a\nb:\n\techo b\n";
    assert!(!read(unused, &["a"]).unwrap().contains("echo b"));
}

#[test]
fn shell_assignments_read_every_target() {
    for line in [
        "SHELL = x",
        "SHELL:=x",
        "override SHELL = x",
        "a: SHELL = x",
    ] {
        assert_eq!(
            read(&format!("{line}\na:\n\techo a\n"), &["a"]),
            None,
            "{line}"
        );
    }
    let mention = "X = $(SHELL)\nMY_SHELL = x\na:\n\techo $$SHELL\n";
    assert!(read(mention, &["a"]).is_some());
}

#[test]
fn a_define_body_is_no_recipe() {
    let text = "a:\n\techo a\ndefine X\n\tsh w.sh\nendef\nb:\n\techo b\n";
    assert!(read(text, &["a"]).unwrap().contains("\tsh w.sh"));
}

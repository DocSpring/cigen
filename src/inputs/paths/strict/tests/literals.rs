//! #802: a variable the step set to a literal earlier reads as that literal.

use super::refused;

/// The step with `{use}` as the variable's use, and as nothing: the second must read, so a
/// refusal of the first is the variable's.
fn with_and_without(step: &str) -> (Option<String>, Option<String>) {
    (
        refused(&step.replace("{use}", "$F")),
        refused(&step.replace("{use}", "")),
    )
}

#[test]
fn a_literal_set_earlier_reads() {
    for step in [
        "EXTRA_FLAGS=\"\"\nrun-as builder rspec $EXTRA_FLAGS spec/models",
        "set -e\nF=\"\"\n\nrun-as deploy rspec $F --format progress spec/api",
        "set -e\nF=--quiet\nsh tools/build.sh $F",
        "set -e\nF='--a --b'\nsh tools/build.sh $F",
        "set -e\nF=\"--a --b\"\nsh tools/build.sh \"$F\"",
        "set -e\nF=tools/build.sh\nsh $F",
        "set -e\nF=tools/build.sh\nsh ${F}",
        "set -e\nexport F=--quiet\nsh tools/build.sh $F",
        "set -e\nF=a; G=--quiet\nsh tools/build.sh $G",
        "set -e\nF=--a\nF=--b\nsh tools/build.sh $F",
        "set -e\nF=--quiet\nif true; then sh tools/build.sh $F; fi",
        "set -e\nF=--quiet\nfor x in a b; do sh tools/build.sh $F; done",
    ] {
        assert_eq!(refused(step), None, "{step}");
    }
}

/// What else could change it (`eval`, `.`, `mapfile`, `${F:=x}`, `IFS`) the grammar refuses on its
/// own: `literals.rs`'s tests show those leave it unread too.
#[test]
fn whatever_could_change_it_leaves_it_unread() {
    let mut failed = Vec::new();
    for step in [
        "set -e\nF=--quiet\nread F < f\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\nread -r F < f\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\ndeclare G=x\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\ntypeset G=x\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\nreadonly G=x\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\nexport F\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\nunset F\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\nfor F in a; do true; done\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\ngetopts ab F\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\nprintf -v F %s x\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\ng() { true; }\ng\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\nF=$X\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\nF=$(cat f)\nsh tools/build.sh {use}",
        "set -e\nif true; then F=--quiet; fi\nsh tools/build.sh {use}",
        "set -e\nF=--quiet\nif true; then F=--loud; fi\nsh tools/build.sh {use}",
        "set -e\nwhile false; do F=--quiet; done\nsh tools/build.sh {use}",
        "set -e\ncase x in a) F=--quiet;; esac\nsh tools/build.sh {use}",
        "set -e\n{ F=--quiet; }\nsh tools/build.sh {use}",
        "set -e\n(F=--quiet)\nsh tools/build.sh {use}",
        "set -e\ntrue && F=--quiet\nsh tools/build.sh {use}",
        "set -e\nF=--quiet && true\nsh tools/build.sh {use}",
        "set -e\ntrue || F=--quiet\nsh tools/build.sh {use}",
        "set -e\nF=--quiet | true\nsh tools/build.sh {use}",
        "set -e\nF=--quiet &\nwait\nsh tools/build.sh {use}",
        "set -e\nF=--quiet true\nsh tools/build.sh {use}",
        "set -e\nsh tools/build.sh {use}\nF=--quiet",
    ] {
        let (with, without) = with_and_without(step);
        if without.is_some() || with.is_none() {
            failed.push(format!("{step:?}: without {without:?}, with {with:?}"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// The literal is read as what it is, so the rules for that value apply (#802).
#[test]
fn the_value_is_read_where_the_variable_stands() {
    for (step, why) in [
        ("cd a; D=tools; sh ./$D/build.sh", None),
        (
            "F=--config; N=me; cargo build $F \"build.rustc-wrapper=\\\"tools/run_$N.sh\\\"\"",
            Some("option that runs a program"),
        ),
        (
            "F=--config; cargo build \"$F\" x",
            Some("option that runs a program"),
        ),
        (
            "N=me; go test --exec=tools/run_$N.sh ./...",
            Some("option that runs a program"),
        ),
        (
            "T=gen.sh; echo x | tee $T; sh gen.sh",
            Some("a file the step wrote"),
        ),
    ] {
        let got = refused(step);
        match why {
            None => assert_eq!(got, None, "{step}"),
            Some(why) => assert!(
                got.as_deref().is_some_and(|got| got.contains(why)),
                "{step}: {got:?}"
            ),
        }
    }
}

#[test]
fn only_plain_text_is_a_literal() {
    for value in [
        "\"*.sh\"", "'*.sh'", "'[ab]'", "'a?'", "'a\\b'", "a\\ b", "~/x", "\"$X\"", "'$X'",
        "\"`x`\"", "a=b", "'a;b'", "'a|b'", "'a#b'", "'{a,b}'",
    ] {
        let step = format!("set -e\nF={value}\nsh tools/build.sh {{use}}");
        let (with, _) = with_and_without(&step);
        assert!(with.is_some(), "{step}");
    }
    // A glob as a script's name is refused as a glob would be.
    assert!(refused("set -e\nNAME=\"*.sh\"\nsh $NAME").is_some());
}

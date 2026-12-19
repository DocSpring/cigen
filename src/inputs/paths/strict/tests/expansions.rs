//! A value cigen doesn't see (a variable, a command's output, a template, a glob, a `$` in text
//! another program reads) stands only where it can't name a script that runs: in a command that
//! runs nothing, an assignment, an output target, or as the workspace root before a literal path.
//! Anywhere else the step is refused, whatever runs it (#126's eleventh review).

use super::{moves, refused};

fn refused_unseen(text: &str) {
    let why = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
    assert!(
        why.contains("a value cigen can't see")
            || why.contains("a path built from a variable")
            || why.contains("an inline program")
            // A script handed to a program through a variable (`S=tools/check.sh bash …`).
            || why.contains("a file that may be in the checkout"),
        "{text}: {why}"
    );
}

#[test]
fn a_value_cigen_cant_see_is_refused_wherever_it_may_name_a_script() {
    for text in [
        "sh $D",
        "bash \"${S}\"",
        "/bin/bash -e $S",
        "bash -o \"$OPT\" x.sh",
        "bash -c \"$CMD\"",
        "timeout 60 bash $S",
        "nice -n 5 bash $S",
        "sudo sh $S",
        "python3 $F",
        "ruby tools/x.rb \"$S\"",
        "awk -f $S /dev/null",
        "xargs rustfmt < $S",
        "cat $S | sh",
        "sh < \"$S\"",
        "{ sh; } < $S",
        "sh tools/*.sh",
        "sh tools/che?k.sh",
        // Text another program runs: `$0` and `$1` count.
        "bash -c 'sh $0' tools/check.sh",
        "S=tools/check.sh bash -c 'sh $S'",
        "perl -e 'system \"sh $ENV{S}\"'",
    ] {
        refused_unseen(text);
    }
    // `make` is refused for its directory options first.
    assert!(refused("make -f $S").is_some());
}

#[test]
fn a_substitution_holding_a_value_cigen_cant_see_is_refused_anywhere() {
    for text in [
        "X=$(sh $S)",
        "echo \"$(cat $F)\"",
        "X=`sh $S`",
        "sh $(echo tools/check.sh)",
    ] {
        refused_unseen(text);
    }
}

#[test]
fn a_value_stands_where_it_cant_name_a_script() {
    for text in [
        "sh tools/check.sh",
        "echo $X \"$(git rev-parse HEAD)\"",
        "printf '%s\\n' \"$X\"",
        "test -n \"$X\"",
        "[ \"$X\" = y ]",
        "[ \"$X\" != y ] || exit 1",
        "exit $?",
        "S=$D",
        "X=$(git rev-parse HEAD)",
        "sh \"$GITHUB_WORKSPACE/tools/check.sh\"",
        "bash -c 'sh tools/check.sh'",
        "true",
        "rm -f .cigen/x.json \"$RUNNER_TEMP/x.json\"",
    ] {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
    // A write to a path built from a variable may be outside the project (#410), and so may a
    // folder or file made there (#564).
    assert!(refused("echo x > \"$OUT\"").is_some_and(|why| why.contains("outside")));
    assert!(
        refused("mkdir -p \"$D\" && touch \"$D/x\"").is_some_and(|why| why.contains("can't see"))
    );
}

#[test]
fn an_expression_in_single_quotes_is_refused() {
    for text in [
        "sh '${{ env.S }}'",
        "bash -c 'sh ${{ env.S }}'",
        "cd '${{ x }}'",
    ] {
        let why = refused(text).unwrap_or_else(|| panic!("{text} was read"));
        assert!(
            why.contains("an expression in single quotes"),
            "{text}: {why}"
        );
    }
}

/// A template reads as a variable: refused where it may name a script, single-quoted text another
/// program runs included, and let stand where a variable may.
#[test]
fn a_template_is_a_value_cigen_cant_see() {
    for text in [
        "sh ${CIGEN_TEMPLATE}",
        "bash -c 'sh ${CIGEN_TEMPLATE}'",
        "cat ${CIGEN_TEMPLATE} | sh",
    ] {
        refused_unseen(text);
    }
    for text in [
        "echo ${CIGEN_TEMPLATE}",
        "X=${CIGEN_TEMPLATE}",
        "echo \"${CIGEN_TEMPLATE}\"",
    ] {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
}

/// What a pipe carries is text cigen doesn't see: a command after `|` must read it without
/// running it (#126's eleventh review, w24 and w26).
#[test]
fn a_pipe_only_feeds_commands_that_dont_run_what_they_read() {
    for text in [
        "S=tools/check.sh; echo $S | xargs sh",
        "printf tools/%s.sh check | xargs -n1 sh",
        "curl -sSf https://sh.rustup.rs | sh -s -- -y",
        "cat tools/list | bash",
        "grep x f | sort | python3",
        // A `sed` or `awk` that may run what it reads, or whose program cigen can't see (#431).
        "echo x | sed e",
        "echo x | sed 's/x/y/e'",
        "echo x | awk '{system($0)}'",
        "echo x | awk '{print | \"sh\"}'",
        "echo x | awk '{\"sh\" | getline y}'",
        "echo x | awk -f tools/x.awk",
        "echo x | awk \"$P\"",
        "echo x | awk '{print}' $F",
        "echo x | sed -f tools/x.sed",
    ] {
        let why = refused(text).unwrap_or_else(|| panic!("{text} was read: {:?}", moves(text)));
        let piped = why.contains("a command after a pipe")
            || why.contains("`xargs` running")
            || why.contains("a download piped into a command");
        assert!(piped, "{text}: {why}");
    }
    for text in [
        "grep -r TODO src | sort | uniq -c | wc -l",
        "cargo test 2>&1 | tee test.log",
        "git log --oneline | head -5 | cut -c1-7 | tr a-z A-Z",
        "jq .x f.json | cat",
        // An inline program proven to filter prints what it reads (#431).
        "echo x | sed -n p",
        "echo x | awk '{print}'",
        "getent ahostsv4 storage | awk 'NR == 1 { print $1 }'",
    ] {
        assert_eq!(refused(text), None, "{text}: {:?}", moves(text));
    }
}

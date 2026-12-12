//! Arithmetic on a loop counter over literal numbers is a number (`counters`); on any other
//! variable it stays refused, since bash evaluates the value as an expression.

use super::refused;

#[test]
fn a_counter_over_literal_numbers_is_a_number() {
    for text in [
        "for attempt in 1 2 3; do sleep $((attempt * 15)); done",
        "for i in 1 2; do echo $((i + 1)); done",
        "for attempt in 1 2 3; do\n  docker compose up -d && exit 0\n  sleep $((attempt * 15))\ndone",
        "for i in 1 2; do for j in 3 4; do sleep $((i * j)); done; done",
    ] {
        assert_eq!(refused(text), None, "{text}");
    }
}

#[test]
fn arithmetic_on_anything_else_stays_refused() {
    for text in [
        // Not a loop counter.
        "sleep $((attempt * 15))",
        "x=3; sleep $((x * 15))",
        // Outside the loop's body.
        "for i in 1 2; do true; done; sleep $((i * 2))",
        // A different loop's counter.
        "for j in 1 2; do sleep $((i * 2)); done",
        // Words that aren't literal numbers.
        "for i in a b; do sleep $((i * 2)); done",
        "for i in $LIST; do sleep $((i * 2)); done",
        "for i in 1 x[$(id)]; do sleep $((i * 2)); done",
        "for i; do sleep $((i * 2)); done",
        // The body sets the counter again.
        "for i in 1 2; do i='a[$(sh run.sh)]'; sleep $((i)); done",
        "for i in 1 2; do read i; sleep $((i)); done",
        // An option cluster ending in its name sets it (#714 review).
        "for i in 1 2; do read -ai < .ci-count; sleep $((i)); done",
        "for i in 1 2; do read -rai < .ci-count; sleep $((i)); done",
        "for i in 1 2; do printf -vi x; sleep $((i)); done",
        "for i in 1 2; do source env.sh; sleep $((i)); done",
        "for i in 1 2; do . ./env.sh; sleep $((i)); done",
        "for i in 1 2; do eval \"$X\"; sleep $((i)); done",
        "f() { i='a[$(sh run.sh)]'; }; for i in 1 2; do f; sleep $((i)); done",
        // A name reference sets it under another name, declared anywhere in the step.
        "declare -n r=i; for i in 1 2; do r='a[$(sh x)]'; sleep $((i)); done",
        "for i in 1 2; do typeset -rn r=i; r='a[$(sh x)]'; sleep $((i)); done",
        "local -n r; for i in 1 2; do sleep $((i)); done",
        // Anything but names, numbers and plain operators.
        "for i in 1 2; do sleep $((i[0])); done",
        "for i in 1 2; do sleep $((i, $(id))); done",
    ] {
        let why = refused(text);
        assert!(why.is_some(), "{text}");
    }
}

#[test]
fn sleep_takes_a_number_it_cant_see() {
    assert_eq!(refused("sleep $DELAY"), None);
    assert_eq!(refused("sleep $((2 * 15))"), None);
}

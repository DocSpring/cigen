//! The scripts a command runs by path (#622), as the step walk gets them to check.

use super::super::carried::Placed;
use super::*;

/// The scripts `text` notes for the step walk, by the move they run at.
fn scripts(text: &str) -> Vec<(usize, Placed)> {
    let mut carried = Carried::default();
    let moves = strict_moves_after(text, false, &Rules::default(), &mut carried);
    assert!(
        !matches!(moves.as_slice(), [Unreadable(_)]),
        "{text}: {moves:?}"
    );
    carried.climbs
}

#[test]
fn a_functions_script_is_placed_at_each_call() {
    let script = || Placed::Script("tools/x.sh".to_string());
    assert_eq!(scripts("f() { sh tools/x.sh; }"), []);
    assert_eq!(
        scripts("f() { sh tools/x.sh; }\nf\ncd src\nf"),
        [(2, script()), (6, script())]
    );
    // The last definition of the name is the one a call runs.
    assert_eq!(scripts("f() { sh tools/x.sh; }\nf() { true; }\nf"), []);
    // A function another function calls runs its scripts there.
    assert_eq!(scripts("f() { sh tools/x.sh; }\ng() { f; }\ng").len(), 1);
}

#[test]
fn a_script_in_text_another_shell_runs_is_placed_at_the_command() {
    assert_eq!(
        scripts("bash -c 'sh tools/x.sh'"),
        [(0, Placed::Script("tools/x.sh".to_string()))]
    );
}

#[test]
fn a_shells_option_cluster_takes_its_values() {
    assert_eq!(
        scripts("bash -eo pipefail tools/x.sh"),
        [(0, Placed::Script("tools/x.sh".to_string()))]
    );
    assert_eq!(scripts("bash -eo pipefail -c 'echo x'"), []);
}

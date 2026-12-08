//! #450: a step naming a file whose path holds a space hashes that file, however the space is
//! quoted: double or single quotes, `$'…'`, or a backslash before it.

mod support;

use support::working_directory::job_hash;

fn config(step: &str) -> String {
    let step = step.replace('\'', "''");
    format!(
        "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        \
         inputs: ['src/**']\n        steps:\n          - run: '{step}'\n"
    )
}

fn editing_moves_the_hash(step: &str) {
    let config = config(step);
    let hash = |text: &str| {
        job_hash(&[
            (".cigen/config.yml", config.as_str()),
            ("src/lib.rs", "pub fn one() {}\n"),
            ("my dir/run me.sh", text),
        ])
    };
    assert_ne!(
        hash("echo one\n"),
        hash("echo two\n"),
        "{step}: editing `my dir/run me.sh` must move the hash"
    );
}

#[test]
fn a_quoted_path_with_a_space_is_hashed() {
    for step in [
        "cat \"my dir/run me.sh\"",
        "cat 'my dir/run me.sh'",
        "cat $'my dir/run me.sh'",
        "cat my\\ dir/run\\ me.sh",
        "sh \"my dir/run me.sh\"",
        "sh 'my dir/run me.sh'",
        "sh my\\ dir/run\\ me.sh",
        "sh $'my dir/run me.sh'",
    ] {
        editing_moves_the_hash(step);
    }
}

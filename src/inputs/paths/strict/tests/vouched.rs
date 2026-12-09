//! The steps after a vouched step cigen couldn't read (`Carried::unknown`): a path outside the
//! project it may have written is refused wherever a written one would be; reading or printing it,
//! and paths in the project, are not.

use super::super::why::Why;
use super::*;

fn after_vouched(text: &str, env: bool) -> Option<String> {
    let mut carried = Carried {
        unknown: true,
        unknown_env: env,
        ..Carried::default()
    };
    match strict_moves_after(text, false, &Rules::default(), &mut carried).as_slice() {
        [Unreadable(why)] => Some(why.clone()),
        _ => None,
    }
}

#[test]
fn a_path_outside_the_project_counts_as_written() {
    for line in [
        "make -f /tmp/rules.mk",
        "sh ~/setup.sh",
        "bundle exec rspec --out=/tmp/r.xml",
        "LD_PRELOAD=/usr/lib/x86_64-linux-gnu/libjemalloc.so.2 bin/rake",
    ] {
        let why = after_vouched(line, false);
        assert!(
            why.as_deref()
                .is_some_and(|why| why.starts_with(Why::AfterVouched.text())),
            "{line}: {why:?}"
        );
        assert_eq!(refused(line), None, "{line} is read on its own");
    }
    for line in [
        "cat /tmp/rules.mk",
        "echo done > /dev/null",
        "sh tools/run_me.sh",
        "bin/rake test",
        "echo \"$(nproc)\"",
    ] {
        assert_eq!(after_vouched(line, false), None, "{line}");
    }
}

#[test]
fn an_environment_file_it_named_refuses_every_later_step() {
    let why = after_vouched("sh tools/run_me.sh", true).unwrap();
    assert!(why.starts_with(Why::AfterVouchedEnv.text()), "{why}");
}

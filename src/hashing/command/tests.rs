use super::run::{MAX_OUTPUT, run};
use super::{
    Handed, MAX_NAMED_OUTPUT, Resolved, digest, key, resolve, with_planned_command_outputs,
};
use crate::hashing::floating::{ReplayChannels, Source, with_source};
use crate::schema::CommandInput;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

fn input(command: &str, name: Option<&str>) -> CommandInput {
    CommandInput {
        command: command.to_string(),
        name: name.map(str::to_string),
        timeout: Some(2),
        reads: Vec::new(),
    }
}

fn live(command: &str, name: Option<&str>) -> Resolved {
    resolve(&input(command, name), std::path::Path::new("."))
}

fn is_used_once(resolved: &Resolved) -> bool {
    resolved.value.starts_with("unresolved ")
}

// It runs the command with bash, which a Windows job never does: command inputs are refused there.
#[cfg(unix)]
#[test]
fn a_command_that_prints_gives_its_exact_bytes() {
    let ran = run("printf 'a\\n\\n'", Duration::from_secs(5), ".".as_ref()).unwrap();
    assert_eq!(ran.stdout, b"a\n\n");
    let full = format!("head -c {MAX_OUTPUT} /dev/zero");
    assert_eq!(
        run(&full, Duration::from_secs(5), ".".as_ref())
            .unwrap()
            .stdout
            .len(),
        MAX_OUTPUT
    );
}

// It runs the command with bash, which a Windows job never does: command inputs are refused there.
#[cfg(unix)]
#[test]
fn each_failure_gives_no_value() {
    let failed = |command: &str| run(command, Duration::from_secs(2), ".".as_ref()).unwrap_err();
    let exit = failed("echo partial; exit 3");
    assert!(
        exit.reason.contains("exited with status 3"),
        "{}",
        exit.reason
    );
    assert!(failed("true").reason.contains("printed nothing"));
    assert!(
        failed("false | cat; echo x").reason.contains("status 1"),
        "pipefail"
    );
    let over = format!("head -c {} /dev/zero", MAX_OUTPUT + 1);
    assert!(failed(&over).reason.contains("more than 1 MiB"));
    assert!(
        failed("read line; echo \"$line\"")
            .reason
            .contains("status 1"),
        "stdin is closed"
    );
}

/// A timeout kills the whole process group: a background child that holds stdout open would
/// otherwise keep the run waiting.
// It runs the command with bash, which a Windows job never does: command inputs are refused there.
#[cfg(unix)]
#[test]
fn a_timeout_kills_the_process_group() {
    let dir = tempfile::tempdir().unwrap();
    let pid_file = dir.path().join("pid");
    let command = format!("sleep 30 & echo $! > {}; echo x; wait", pid_file.display());
    let started = Instant::now();
    let failed = run(&command, Duration::from_secs(1), ".".as_ref()).unwrap_err();
    assert!(
        failed.reason.contains("timeout of 1 s"),
        "{}",
        failed.reason
    );
    assert!(started.elapsed() < Duration::from_secs(10));
    let pid = std::fs::read_to_string(&pid_file).unwrap();
    // Killed means gone or a zombie: where the runner's first process doesn't reap orphans, a
    // killed child stays a zombie, which `kill -0` still finds.
    let running = || {
        let stat = std::process::Command::new("ps")
            .args(["-o", "stat=", "-p", pid.trim()])
            .output()
            .unwrap();
        let state = String::from_utf8_lossy(&stat.stdout);
        let state = state.trim();
        !state.is_empty() && !state.starts_with('Z')
    };
    let deadline = Instant::now() + Duration::from_secs(3);
    while running() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(!running(), "the background sleep survived the timeout");
}

// It runs the command with bash, which a Windows job never does: command inputs are refused there.
#[cfg(unix)]
#[test]
fn a_named_input_gets_its_output_less_one_newline() {
    let resolved = live("printf 'v1\\n\\n'", Some("VALUE"));
    assert_eq!(
        resolved.value,
        digest(b"v1\n\n"),
        "the hash covers every byte"
    );
    assert_eq!(resolved.env.as_deref(), Some("v1\n"));
    assert!(resolved.described.contains(&digest(b"v1\n\n")));
    assert!(!resolved.described.contains("v1\n"), "never the output");
    assert_eq!(live("printf 'v1\\n'", None).env, None);
}

// It runs the command with bash, which a Windows job never does: command inputs are refused there.
#[cfg(unix)]
#[test]
fn a_failed_command_is_used_once_and_empties_its_variable() {
    let resolved = live("echo out; exit 4", Some("VALUE"));
    assert!(is_used_once(&resolved), "{resolved:?}");
    assert_eq!(resolved.env.as_deref(), Some(""));
    assert!(
        resolved.described.contains("exited with status 4"),
        "{resolved:?}"
    );
    let binary = live("printf 'a\\0b'", Some("VALUE"));
    assert!(is_used_once(&binary), "a NUL can't be in a variable");
    assert!(
        !is_used_once(&live("printf 'a\\0c'", None)),
        "unnamed: hashed"
    );
}

/// Under a plan, the job hashes what the plan's run printed, and never runs the command (here
/// one that would fail).
#[test]
fn a_planned_job_hashes_its_plans_output() {
    let sha = digest(b"planned\n");
    let handed = |value: Option<&str>| {
        BTreeMap::from([(
            "2s exit 9".to_string(),
            Handed {
                sha256: Some(sha.clone()),
                bytes: Some(8),
                value: value.map(str::to_string),
                failed: None,
            },
        )])
    };
    let resolved = with_planned_command_outputs(handed(None), || live("exit 9", None));
    assert_eq!(resolved.value, sha);
    let resolved =
        with_planned_command_outputs(handed(Some("planned\n")), || live("exit 9", Some("V")));
    assert_eq!(resolved.value, sha);
    assert_eq!(resolved.env.as_deref(), Some("planned"));
    // A value that isn't the one the digest names isn't used: the job runs the command.
    let resolved =
        with_planned_command_outputs(handed(Some("other\n")), || live("exit 9", Some("V")));
    assert!(is_used_once(&resolved), "{resolved:?}");
    let failed = BTreeMap::from([(
        "2s exit 9".to_string(),
        Handed {
            failed: Some("it timed out".to_string()),
            ..Handed::default()
        },
    )]);
    let resolved = with_planned_command_outputs(failed, || live("exit 9", Some("V")));
    assert!(is_used_once(&resolved));
    assert!(
        resolved
            .described
            .contains("the plan's run failed: it timed out")
    );
    assert_eq!(resolved.env.as_deref(), Some(""));
}

#[test]
fn replay_never_runs_a_command() {
    let as_of = |channels: ReplayChannels| Source::AsOf {
        date: "2026-01-01".to_string(),
        channels: Rc::new(channels),
    };
    let marker = tempfile::tempdir().unwrap();
    let file = marker.path().join("ran");
    let command = format!("touch {}; echo x", file.display());
    let resolved = with_source(as_of(ReplayChannels::default()), || live(&command, None));
    assert!(is_used_once(&resolved), "by default the job runs");
    let fixed = ReplayChannels::default().assuming_fixed_commands();
    let resolved = with_source(as_of(fixed), || live(&command, None));
    assert_eq!(resolved.value, "not run");
    let no_resolve = Source::Fixed {
        channels: Rc::new(ReplayChannels::default()),
    };
    assert_eq!(
        with_source(no_resolve, || live(&command, None)).value,
        "not run"
    );
    assert!(!file.exists(), "replay ran the command");
}

/// A named output travels through GitHub's job outputs, so it's capped at 64 KiB; an unnamed one
/// hands on only its digest, and keeps the 1 MiB cap.
// It runs the command with bash, which a Windows job never does: command inputs are refused there.
#[cfg(unix)]
#[test]
fn a_named_output_over_64_kib_runs_the_job() {
    let print = |bytes: usize| format!("head -c {bytes} /dev/zero | tr '\\0' a");
    let at_cap = live(&print(MAX_NAMED_OUTPUT), Some("BIG"));
    assert!(!is_used_once(&at_cap), "{at_cap:?}");
    assert_eq!(at_cap.env.as_ref().map(String::len), Some(MAX_NAMED_OUTPUT));
    let over = live(&print(MAX_NAMED_OUTPUT + 1), Some("BIG"));
    assert!(is_used_once(&over), "{over:?}");
    assert!(over.described.contains("over the 64 KiB"), "{over:?}");
    assert_eq!(over.env.as_deref(), Some(""));
    assert!(
        !is_used_once(&live(&print(MAX_NAMED_OUTPUT + 1), None)),
        "unnamed: hashed"
    );
}

/// The same text with two timeouts runs twice, in either order: the one that times out gives a
/// value used once, and the other its output.
// It runs the command with bash, which a Windows job never does: command inputs are refused there.
#[cfg(unix)]
#[test]
fn each_timeout_runs_the_command_on_its_own() {
    let with = |command: &str, timeout: u64| CommandInput {
        command: command.to_string(),
        name: None,
        timeout: Some(timeout),
        reads: Vec::new(),
    };
    let here = std::path::Path::new(".");
    for command in ["sleep 2; echo slow-one", "sleep 2; echo slow-two"] {
        let (short, long) = (with(command, 1), with(command, 4));
        assert_ne!(key(&short), key(&long));
        let order = if command.ends_with("one") {
            [&short, &long]
        } else {
            [&long, &short]
        };
        let resolved: Vec<Resolved> = order.iter().map(|input| resolve(input, here)).collect();
        let (short_resolved, long_resolved) = if command.ends_with("one") {
            (&resolved[0], &resolved[1])
        } else {
            (&resolved[1], &resolved[0])
        };
        assert!(
            is_used_once(short_resolved),
            "{command}: {short_resolved:?}"
        );
        assert!(!is_used_once(long_resolved), "{command}: {long_resolved:?}");
        assert_eq!(
            long_resolved.value,
            digest(format!("{}\n", &command[14..]).as_bytes())
        );
    }
}

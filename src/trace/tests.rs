use super::*;

const S: i64 = 1_000_000;

fn job(name: &str, created: i64, started: Option<i64>, completed: i64, conclusion: &str) -> Job {
    Job {
        name: name.to_string(),
        created: created * S,
        started: started.map(|t| t * S),
        completed: Some(completed * S),
        conclusion: conclusion.to_string(),
        runner: format!("runner-{name}"),
        url: String::new(),
        steps: Vec::new(),
    }
}

const WORKFLOW: &str = "jobs:\n  build:\n    runs-on: x\n  lint:\n    runs-on: x\n  test:\n    name: Tests\n    needs: build\n    strategy: {matrix: {shard: [1, 2]}}\n  deploy:\n    needs: [test, lint]\n";

fn run() -> Run {
    Run {
        title: "CI #7".into(),
        created: 0,
        in_progress: false,
        now: 100 * S,
    }
}

/// build (0-10) → test shards (12-30, 12-40) → deploy (41-50); lint (0-45) runs beside them.
fn jobs() -> Vec<Job> {
    vec![
        job("build", 0, Some(1), 10, "success"),
        job("lint", 0, Some(2), 45, "success"),
        job("Tests (1)", 10, Some(12), 30, "success"),
        job("Tests (2)", 10, Some(12), 40, "success"),
        job("deploy", 45, Some(46), 50, "success"),
    ]
}

fn names(jobs: &[Job], path: &[usize]) -> Vec<String> {
    path.iter().map(|&i| jobs[i].name.clone()).collect()
}

#[test]
fn the_critical_path_follows_the_need_that_finished_last() {
    let needs = workflow_needs(WORKFLOW).unwrap();
    let jobs = jobs();
    // deploy waited for lint (45), not the slower test shard (40).
    assert_eq!(
        names(&jobs, &critical_path(&jobs, &needs).jobs),
        ["lint", "deploy"]
    );
    let mut slow_tests = jobs.clone();
    slow_tests[3].completed = Some(44 * S);
    slow_tests[1].completed = Some(20 * S);
    assert_eq!(
        names(&slow_tests, &critical_path(&slow_tests, &needs).jobs),
        ["build", "Tests (2)", "deploy"]
    );
}

#[test]
fn without_the_workflow_the_path_is_the_last_job() {
    let jobs = jobs();
    assert_eq!(
        names(&jobs, &critical_path(&jobs, &Needs::default()).jobs),
        ["deploy"]
    );
    assert!(critical_path(&[], &Needs::default()).jobs.is_empty());
}

#[test]
fn names_map_to_jobs_by_name_matrix_values_and_reusable_callers() {
    let needs = workflow_needs(
        "jobs:\n  a:\n    name: Build it\n  b:\n    needs: a\n  c:\n    name: ${{ matrix.x }}\n    needs: [a, b]\n",
    )
    .unwrap();
    assert_eq!(needs.id_of("Build it"), Some("a"));
    assert_eq!(needs.id_of("a"), Some("a"));
    assert_eq!(needs.id_of("c"), Some("c"));
    // `c`'s name is an expression: any shown name matches it when nothing else does.
    assert_eq!(needs.id_of("linux"), Some("c"));
    // `b (linux, 1)` could be `b`'s matrix instance or `c` named so: ambiguous.
    assert_eq!(
        needs.lookup("b (linux, 1)"),
        Lookup::Ambiguous(vec!["b", "c"])
    );
    assert!(needs.of("b (x)").is_empty());
    assert_eq!(needs.of("c"), ["a", "b"]);
    let plain = workflow_needs("jobs:\n  a:\n    name: Build it\n  b:\n    needs: a\n").unwrap();
    assert_eq!(plain.id_of("b (linux, 1)"), Some("b"));
    assert_eq!(plain.id_of("b / upload"), Some("b"));
    assert_eq!(plain.id_of("b (x) / upload"), Some("b"));
    assert_eq!(plain.of("b (x)"), ["a"]);
    assert_eq!(
        needs.of("nothing"),
        ["a", "b"],
        "the expression name matches anything"
    );
    let plain = workflow_needs("jobs:\n  a:\n    needs: b\n  b: {}\n").unwrap();
    assert!(plain.of("nothing").is_empty());
}

#[test]
fn each_job_has_a_track_with_its_wait_its_span_and_its_steps() {
    let mut jobs = jobs();
    jobs[0].steps = vec![Step {
        name: "Checkout".into(),
        started: Some(2 * S),
        completed: Some(4 * S),
        conclusion: "success".into(),
    }];
    jobs.push(Job {
        started: None,
        ..job("docs", 0, None, 0, "skipped")
    });
    let needs = workflow_needs(WORKFLOW).unwrap();
    let trace = chrome_trace(&run(), &jobs, &needs);
    let events = trace["traceEvents"].as_array().unwrap();
    let find = |name: &str, tid: u64| {
        events
            .iter()
            .find(|event| event["name"] == name && event["tid"] == tid && event["ph"] != "M")
            .unwrap_or_else(|| panic!("no `{name}` on track {tid}: {trace:#}"))
    };
    let thread = |tid: u64| {
        events
            .iter()
            .find(|event| event["name"] == "thread_name" && event["tid"] == tid)
            .map(|event| event["args"]["name"].as_str().unwrap().to_string())
    };
    assert_eq!(thread(0).as_deref(), Some("critical path"));
    // Tracks in the order the jobs started; `docs` never started, so it sorts by when it was queued.
    assert_eq!(thread(1).as_deref(), Some("docs (runner-docs)"));
    assert_eq!(thread(2).as_deref(), Some("build (runner-build)"));
    let build = find("build", 2);
    assert_eq!(
        (build["ts"].as_i64(), build["dur"].as_i64()),
        (Some(S), Some(9 * S))
    );
    let wait = find("queued", 2);
    assert_eq!(
        (wait["ts"].as_i64(), wait["dur"].as_i64()),
        (Some(0), Some(S))
    );
    assert_eq!(find("Checkout", 2)["dur"].as_i64(), Some(2 * S));
    let docs = find("docs (skipped)", 1);
    assert_eq!(
        (docs["ph"].as_str(), docs["cat"].as_str()),
        (Some("i"), Some("skipped"))
    );
    // The critical path's jobs are on track 0 as well, marked.
    let deploy = find("deploy", 0);
    assert_eq!(deploy["args"]["critical"], true);
    assert_eq!(find("lint", 0)["args"]["critical"], true);
    assert!(
        !events
            .iter()
            .any(|event| event["name"] == "build" && event["tid"] == 0),
        "build isn't on the path"
    );
    assert_eq!(trace["displayTimeUnit"], "ms");
}

/// #511's review: a job named with an expression (`Test ${{ matrix.os }}`) still joins the path.
#[test]
fn a_name_with_an_expression_matches_as_a_pattern() {
    let needs = workflow_needs(
        "jobs:\n  build:\n    runs-on: x\n  test:\n    name: Test ${{ matrix.os }} on ${{ matrix.node }}\n    needs: build\n  deploy:\n    needs: test\n",
    )
    .unwrap();
    assert_eq!(needs.id_of("Test linux on 22"), Some("test"));
    assert_eq!(needs.id_of("Test linux"), None);
    assert_eq!(needs.id_of("Build linux on 22"), None);
    let jobs = vec![
        job("build", 0, Some(1), 10, "success"),
        job("Test a on 1", 10, Some(11), 20, "success"),
        job("Test b on 1", 10, Some(11), 30, "success"),
        job("deploy", 30, Some(31), 40, "success"),
    ];
    let path = critical_path(&jobs, &needs);
    assert_eq!(names(&jobs, &path.jobs), ["build", "Test b on 1", "deploy"]);
    assert!(path.warnings.is_empty(), "{:?}", path.warnings);
}

/// Two expression names that could both be the shown one match neither; the path says it stopped.
#[test]
fn a_path_that_stops_at_an_unmatched_need_says_so() {
    let needs = workflow_needs(
        "jobs:\n  a:\n    name: Test ${{ matrix.os }}\n  b:\n    name: Test ${{ matrix.node }}\n  deploy:\n    needs: [a, b]\n",
    )
    .unwrap();
    assert_eq!(needs.id_of("Test x"), None);
    let jobs = vec![
        job("Test x", 0, Some(1), 10, "success"),
        job("deploy", 10, Some(11), 20, "success"),
    ];
    let path = critical_path(&jobs, &needs);
    assert_eq!(names(&jobs, &path.jobs), ["deploy"]);
    assert_eq!(path.warnings.len(), 2, "{:?}", path.warnings);
    assert!(
        path.warnings[0].contains("`deploy` needs `a`") && path.warnings[0].contains("ambiguous"),
        "{:?}",
        path.warnings
    );
}

/// #511's second review: `Build (linux)` is the matrix job named `Build (${{ matrix.os }})`, by
/// its whole name, not a plain `Build` by its name without the values; when both could be it,
/// the name is ambiguous rather than guessed.
#[test]
fn the_whole_name_as_a_pattern_comes_before_the_name_without_its_values() {
    let needs = workflow_needs(
        "jobs:\n  build:\n    name: Build (${{ matrix.os }})\n  plain:\n    name: Build tools\n",
    )
    .unwrap();
    assert_eq!(needs.id_of("Build (linux)"), Some("build"));
    let both =
        workflow_needs("jobs:\n  matrix:\n    name: Build (${{ matrix.os }})\n  Build: {}\n")
            .unwrap();
    assert_eq!(
        both.lookup("Build (linux)"),
        Lookup::Ambiguous(vec!["Build", "matrix"])
    );
    assert_eq!(both.id_of("Build"), Some("Build"));
}

/// Clock skew and steps outside their job: every span has a length of zero or more, and steps
/// nest inside their job. A job still running ends when the run was read.
#[test]
fn spans_never_run_backwards_or_outside_their_job() {
    let mut skewed = job("skew", 0, Some(10), 9, "success");
    skewed.steps = vec![Step {
        name: "outside".into(),
        started: Some(5 * S),
        completed: Some(20 * S),
        conclusion: "success".into(),
    }];
    let mut running = job("running", 0, Some(10), 0, "");
    running.completed = None;
    running.steps = vec![Step {
        name: "still going".into(),
        started: Some(15 * S),
        completed: None,
        conclusion: String::new(),
    }];
    let mut run = run();
    run.in_progress = true;
    let jobs = [skewed, running];
    let trace = chrome_trace(&run, &jobs, &Needs::default());
    let events = trace["traceEvents"].as_array().unwrap();
    let find = |name: &str| {
        events
            .iter()
            .find(|event| event["name"] == name && event["ph"] == "X")
            .unwrap_or_else(|| panic!("no `{name}`: {trace:#}"))
    };
    assert_eq!(find("skew")["dur"].as_i64(), Some(0));
    let outside = find("outside");
    assert_eq!(
        (outside["ts"].as_i64(), outside["dur"].as_i64()),
        (Some(10 * S), Some(0))
    );
    let running = find("running");
    assert_eq!(
        (running["ts"].as_i64(), running["dur"].as_i64()),
        (Some(10 * S), Some(90 * S))
    );
    let going = find("still going");
    assert_eq!(going["dur"].as_i64(), Some(85 * S));
    assert_eq!(going["args"]["conclusion"], "in progress");
    assert!(
        events
            .iter()
            .all(|event| event["dur"].as_i64().unwrap_or(0) >= 0),
        "{trace:#}"
    );
    let title = events
        .iter()
        .find(|event| event["name"] == "process_name")
        .unwrap();
    assert_eq!(title["args"]["name"], "CI #7 (in progress)");
}

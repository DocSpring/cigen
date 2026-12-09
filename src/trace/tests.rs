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
        names(&jobs, &critical_path(&jobs, &needs)),
        ["lint", "deploy"]
    );
    let mut slow_tests = jobs.clone();
    slow_tests[3].completed = Some(44 * S);
    slow_tests[1].completed = Some(20 * S);
    assert_eq!(
        names(&slow_tests, &critical_path(&slow_tests, &needs)),
        ["build", "Tests (2)", "deploy"]
    );
}

#[test]
fn without_the_workflow_the_path_is_the_last_job() {
    let jobs = jobs();
    assert_eq!(
        names(&jobs, &critical_path(&jobs, &Needs::default())),
        ["deploy"]
    );
    assert!(critical_path(&[], &Needs::default()).is_empty());
}

#[test]
fn names_map_to_jobs_by_name_matrix_values_and_reusable_callers() {
    let needs = workflow_needs(
        "jobs:\n  a:\n    name: Build it\n  b:\n    needs: a\n  c:\n    name: ${{ matrix.x }}\n    needs: [a, b]\n",
    )
    .unwrap();
    assert_eq!(needs.id_of("Build it"), Some("a"));
    assert_eq!(needs.id_of("a"), Some("a"));
    assert_eq!(needs.id_of("b (linux, 1)"), Some("b"));
    assert_eq!(needs.id_of("b / upload"), Some("b"));
    assert_eq!(needs.id_of("c"), Some("c"));
    assert_eq!(needs.id_of("whatever"), None);
    assert_eq!(needs.of("b (x)"), ["a"]);
    assert_eq!(needs.of("c"), ["a", "b"]);
    assert!(needs.of("nothing").is_empty());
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

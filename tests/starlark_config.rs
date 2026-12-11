//! #648: `.star` files in `.cigen/` build config at generate time. What they register joins the
//! document the YAML files build, under the same rules, and they see only the files git tracks.

mod support;

use serde_json::Value;
use support::fixture_repo::FixtureRepo;

/// An invented project: a test suite split into shards, and a lint job.
fn project() -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/lint.yml",
            "image: node:latest\nsteps:\n  - run: npm run lint\n",
        )
        .write("suite/shards.txt", "unit\nfeature\n")
        .write(".gitignore", "build/\n");
    repo
}

/// The project's whole config, as `cigen expand` prints it.
fn expand(repo: &FixtureRepo) -> Result<Value, String> {
    let output = support::cigen()
        .args(["expand", "--format", "json"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    if output.status.success() {
        Ok(serde_json::from_slice(&output.stdout).unwrap())
    } else {
        Err(format!(
            "{}{}{:?}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout),
            output.status
        ))
    }
}

fn jobs(config: &Value) -> Vec<String> {
    config["workflows"]["ci"]["jobs"]
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect()
}

const SHARDS: &str = r#"
load("//lib/suite.star", "shard_job")

for name in repo.read("suite/shards.txt").splitlines():
    shard_job(name)
"#;

const HELPER: &str = r#"
def shard_job(name, image = "node:latest"):
    cigen.job("ci", "test/" + name, image = image, steps = [{"run": "npm test -- " + name}])
"#;

#[test]
fn a_loop_builds_the_jobs_yaml_would_list() {
    let repo = project();
    repo.write(".cigen/shards.star", SHARDS)
        .write(".cigen/lib/suite.star", HELPER);
    repo.commit("star");
    let config = expand(&repo).unwrap();
    assert_eq!(jobs(&config), ["lint", "test/feature", "test/unit"]);
    assert_eq!(
        config["workflows"]["ci"]["jobs"]["test/unit"]["steps"][0]["run"],
        "npm test -- unit"
    );

    // The same jobs written as YAML make the same document.
    let yaml = project();
    for name in ["unit", "feature"] {
        yaml.write(
            &format!(".cigen/workflows/ci/jobs/test/{name}.yml"),
            &format!("image: node:latest\nsteps:\n  - run: npm test -- {name}\n"),
        );
    }
    yaml.commit("yaml");
    assert_eq!(expand(&yaml).unwrap(), config);
}

#[test]
fn explain_names_the_call_that_built_a_job() {
    let repo = project();
    repo.write(".cigen/shards.star", SHARDS)
        .write(".cigen/lib/suite.star", HELPER)
        // What `repo.exists` looks for and the patterns `repo.glob` lists are listed too.
        .write(
            ".cigen/look.star",
            "if repo.exists(\"suite/none.txt\") or repo.glob(\"suite/*.md\"):\n    fail(\"none\")\n",
        );
    repo.commit("star");
    let explain = |job: &str| {
        let output = support::cigen()
            .args(["explain", job])
            .current_dir(repo.path())
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };
    let built = explain("test/unit");
    assert!(
        built.contains("Built by `.cigen/lib/suite.star:3`, a `.star` file."),
        "{built}"
    );
    assert!(
        built.contains(
            "The `.star` files look at `suite/*.md`, `suite/none.txt`, `suite/shards.txt`: a \
             change there can change this job."
        ),
        "{built}"
    );
    let lint = explain("lint");
    assert!(
        !lint.contains("Built by") && !lint.contains(".star` files look"),
        "lint is YAML: {lint}"
    );

    let output = support::cigen()
        .args(["explain", "test/unit", "--format", "json"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(json["built_by"], ".cigen/lib/suite.star:3");
    assert_eq!(
        json["star_reads"],
        serde_json::json!(["suite/*.md", "suite/none.txt", "suite/shards.txt"])
    );
}

/// The generated files come from the `.star` files and what they read, so changing a file a
/// `.star` file reads, with no change under `.cigen/`, makes them stale until regenerated.
#[test]
fn a_change_to_a_file_a_star_reads_makes_the_generated_files_stale() {
    let repo = project();
    repo.write(".cigen/shards.star", SHARDS)
        .write(".cigen/lib/suite.star", HELPER);
    repo.commit("star");
    let generate = |check: bool| {
        let mut command = support::cigen();
        command.arg("generate").current_dir(repo.path());
        if check {
            command.arg("--check");
        }
        command.output().unwrap()
    };
    let generated = generate(false);
    assert!(generated.status.success(), "{generated:?}");
    repo.commit("generated");
    let fresh = generate(true);
    assert!(fresh.status.success(), "{fresh:?}");

    repo.write("suite/shards.txt", "unit\nfeature\nsystem\n");
    repo.commit("a third shard");
    let stale = generate(true);
    assert!(!stale.status.success(), "{stale:?}");

    let regenerated = generate(false);
    assert!(regenerated.status.success(), "{regenerated:?}");
    repo.commit("regenerated");
    let fresh = generate(true);
    assert!(fresh.status.success(), "{fresh:?}");
}

#[test]
fn a_job_both_yaml_and_a_star_define_is_refused() {
    let repo = project();
    repo.write(
        ".cigen/jobs.star",
        // Keys lint.yml doesn't set: the job is refused whole, never merged.
        "\n\ncigen.job(\"ci\", \"lint\", env = {\"CI\": \"1\"})\n",
    );
    repo.commit("star");
    let error = expand(&repo).unwrap_err();
    assert!(
        error.contains("defined_twice") || error.contains("defined in both"),
        "{error}"
    );
    assert!(
        error.contains("lint.yml") && error.contains("jobs.star"),
        "{error}"
    );
    assert!(
        error.contains("\"line\": 3"),
        "the line of the call: {error}"
    );
    assert!(
        error.contains("`workflows.ci.jobs.lint` is defined"),
        "the job, whole: {error}"
    );
}

/// A command or template is whole, like a job: defined in YAML and in a `.star` file, or twice in
/// `.star` files, it's refused, never merged.
#[test]
fn a_command_or_template_defined_twice_is_refused() {
    let refused = |yaml: Option<(&str, &str)>, star: &str, path: &str| {
        let repo = project();
        if let Some((file, text)) = yaml {
            repo.write(file, text);
        }
        repo.write(".cigen/more.star", star);
        repo.commit("twice");
        let error = expand(&repo).unwrap_err();
        assert!(error.contains("defined_twice"), "{path}: {error}");
        assert!(
            error.contains(&format!("`{path}` is defined")),
            "{path}: {error}"
        );
        assert!(error.contains("more.star"), "{path}: {error}");
    };
    refused(
        Some((".cigen/commands/setup.yml", "run: npm ci\n")),
        "cigen.command(\"setup\", env = {\"CI\": \"1\"})\n",
        "commands.setup",
    );
    refused(
        Some((".cigen/templates/base.yml", "image: node:latest\n")),
        "cigen.template(\"base\", retries = 2)\n",
        "templates.base",
    );
    refused(
        None,
        "cigen.template(\"base\", image = \"node:latest\")\ncigen.template(\"base\", retries = 2)\n",
        "templates.base",
    );
}

#[test]
fn a_workflow_key_both_sides_set_is_refused_and_jobs_may_join_a_yaml_workflow() {
    let repo = project();
    repo.write(
        ".cigen/workflows/ci/config.yml",
        "github:\n  permissions:\n    contents: read\n",
    )
    .write(
        ".cigen/more.star",
        "cigen.job(\"ci\", \"build\", image = \"node:latest\", steps = [{\"run\": \"make\"}])\n",
    );
    repo.commit("join");
    assert_eq!(jobs(&expand(&repo).unwrap()), ["build", "lint"]);

    repo.write(
        ".cigen/workflow.star",
        "cigen.workflow(\"ci\", github = {\"permissions\": {\"contents\": \"write\"}})\n",
    );
    repo.commit("clash");
    let error = expand(&repo).unwrap_err();
    assert!(error.contains("workflows.ci.github"), "{error}");
}

#[test]
fn a_loaded_file_cannot_register_at_its_top_level() {
    let repo = project();
    repo.write(".cigen/entry.star", "load(\"//lib/eager.star\", \"x\")\n")
        .write(
            ".cigen/lib/eager.star",
            "x = 1\ncigen.job(\"ci\", \"eager\", image = \"node:latest\", steps = [])\n",
        );
    repo.commit("eager");
    let error = expand(&repo).unwrap_err();
    assert!(
        error.contains("starlark_error") || error.contains("loaded file"),
        "{error}"
    );
    assert!(error.contains("eager.star"), "{error}");
}

#[test]
fn loads_that_cycle_leave_the_directory_or_follow_a_link_are_refused() {
    let repo = project();
    repo.write(".cigen/entry.star", "load(\"//a.star\", \"a\")\n")
        .write(".cigen/a.star", "load(\"b.star\", \"b\")\na = 1\n")
        .write(".cigen/b.star", "load(\"//a.star\", \"a\")\nb = 1\n");
    repo.commit("cycle");
    let error = expand(&repo).unwrap_err();
    assert!(
        error.contains("cycle") && error.contains("a.star -> "),
        "{error}"
    );

    let repo = project();
    repo.write(".cigen/entry.star", "load(\"../tools/x.star\", \"x\")\n")
        .write("tools/x.star", "x = 1\n");
    repo.commit("outside");
    assert!(expand(&repo).unwrap_err().contains("leaves"));

    #[cfg(unix)]
    {
        let repo = project();
        repo.write(".cigen/entry.star", "load(\"//lib/x.star\", \"x\")\n")
            .write("tools/x.star", "x = 1\n");
        std::os::unix::fs::symlink(repo.path().join("tools"), repo.path().join(".cigen/lib"))
            .unwrap();
        repo.commit("link");
        assert!(expand(&repo).unwrap_err().contains("link"));
    }
}

#[test]
fn values_that_are_not_config_name_their_field() {
    let repo = project();
    repo.write(
        ".cigen/bad.star",
        "cigen.job(\"ci\", \"t\", image = \"x\", timeout = 1.5, steps = [])\n",
    );
    repo.commit("float");
    let error = expand(&repo).unwrap_err();
    assert!(
        error.contains("workflows.ci.jobs.t.timeout") && error.contains("float"),
        "{error}"
    );

    let repo = project();
    repo.write(
        ".cigen/bad.star",
        "def f():\n    pass\ncigen.job(\"ci\", \"t\", image = \"x\", steps = [{\"run\": f}])\n",
    );
    repo.commit("function");
    let error = expand(&repo).unwrap_err();
    assert!(error.contains("steps[0].run"), "{error}");
}

#[test]
fn a_schema_error_in_a_built_job_points_at_its_call() {
    let repo = project();
    repo.write(
        ".cigen/bad.star",
        "\n\n\ncigen.job(\"ci\", \"t\", image = \"x\", stepz = [])\n",
    );
    repo.commit("typo");
    let error = expand(&repo).unwrap_err();
    assert!(error.contains("stepz"), "{error}");
    assert!(
        error.contains("bad.star") && error.contains("\"line\": 4"),
        "{error}"
    );
}

#[test]
fn repo_sees_only_tracked_files() {
    let repo = project();
    repo.write(
        ".cigen/files.star",
        r#"
for path in repo.glob("suite/**/*.txt"):
    cigen.job("ci", "check/" + path.split("/")[-1][:-4], image = "x", steps = [{"run": "cat " + path}])
"#,
    );
    repo.commit("glob");
    let before = expand(&repo).unwrap();
    assert_eq!(jobs(&before), ["check/shards", "lint"]);

    // An untracked file and an ignored one that match change nothing.
    repo.write("suite/local.txt", "untracked\n")
        .write("build/suite/out.txt", "ignored\n");
    assert_eq!(expand(&repo).unwrap(), before);

    repo.write(".cigen/read.star", "repo.read(\"suite/local.txt\")\n");
    let error = expand(&repo).unwrap_err();
    assert!(error.contains("doesn't track"), "{error}");

    repo.write(".cigen/read.star", "repo.read(\"../outside.txt\")\n");
    assert!(expand(&repo).unwrap_err().contains("leaves the project"));

    repo.write(
        ".cigen/read.star",
        "if repo.exists(\"suite/local.txt\") or not repo.exists(\"suite/shards.txt\"):\n    fail(\"exists\")\n",
    );
    expand(&repo).unwrap();
}

#[test]
fn yaml_decode_reads_yaml_as_config_files_do() {
    let repo = project();
    repo.write("suite/matrix.yml", "browsers:\n  - chrome\n  - firefox\n")
        .write(
            ".cigen/browsers.star",
            r#"
for browser in yaml.decode(repo.read("suite/matrix.yml"))["browsers"]:
    cigen.job("ci", "e2e/" + browser, image = "x", steps = [{"run": "e2e " + browser}])
"#,
        );
    repo.commit("yaml");
    assert_eq!(
        jobs(&expand(&repo).unwrap()),
        ["e2e/chrome", "e2e/firefox", "lint"]
    );
}

#[test]
fn runaway_loops_and_recursion_stop_with_an_error() {
    let repo = project();
    repo.write(
        ".cigen/loop.star",
        "n = 0\nfor i in range(1000000000):\n    n += i\n",
    );
    repo.commit("loop");
    let error = expand(&repo).unwrap_err();
    assert!(error.contains("ticks"), "{error}");

    let repo = project();
    repo.write(".cigen/deep.star", "def f(n):\n    return f(n + 1)\nf(0)\n");
    repo.commit("deep");
    let error = expand(&repo).unwrap_err();
    assert!(error.contains("deep.star"), "{error}");
}

/// Each step that asks for far more memory than a config needs fails with an error, never a
/// panic or an abort. Starlark checks its heap limit between instructions, after a step has
/// allocated, so a single step this large is the evaluator's allocator's to refuse.
#[test]
fn steps_that_ask_for_huge_amounts_of_memory_fail_cleanly() {
    let clean = |text: &str| -> Value {
        let repo = project();
        repo.write(".cigen/huge.star", text);
        repo.commit("huge");
        let error = expand(&repo).unwrap_err();
        for crash in ["panicked", "memory allocation", "SIGABRT", "signal"] {
            assert!(!error.contains(crash), "{text}: {error}");
        }
        let json = &error[error.find('{').unwrap()..=error.rfind('}').unwrap()];
        let first = serde_json::from_str::<Value>(json).unwrap()["errors"][0].clone();
        assert_eq!(first["code"], "starlark_error", "{text}: {error}");
        assert_eq!(first["file"], ".cigen/huge.star", "{text}: {error}");
        first
    };
    // In a helper, at run time: at the step's line and in its function, past the ceiling.
    for probe in ["'x' * n", "list(range(n // 10))", "[0] * n"] {
        let error = clean(&format!(
            "def make(n):\n    return {probe}\nbig = make(1000000000)\n"
        ));
        assert_eq!(error["line"], 2, "{probe}: {error}");
        let message = error["message"].as_str().unwrap();
        assert!(
            message.contains("the evaluator held") && message.contains("pass the 256 MiB"),
            "{probe}: {error}"
        );
        assert!(message.ends_with(", in `make`"), "{probe}: {error}");
    }
    // At a file's top level, starlark builds a value from constants and variables it already
    // knows as it compiles the statement, before the statement starts: the file is right, and the
    // line, when there is one, is the statement before.
    for probe in [
        "'x' * 1000000000",
        "list(range(100000000))",
        "[0] * 1000000000",
    ] {
        clean(&format!("big = {probe}\n"));
    }
    // Written with a float, as `1e9`, each is a type error.
    for probe in ["'x' * 1e9", "list(range(1e8))", "[0] * 1e9"] {
        let error = clean(&format!("n = 1\nbig = {probe}\n"));
        assert_eq!(error["line"], 2, "{probe}: {error}");
    }
}

/// A value nested as deep as the tick budget allows can be frozen (a helper's top level is
/// frozen when it's loaded) and printed without overflowing the evaluator's stack, and comparing a
/// deep value stops at starlark's own recursion limit with an error.
#[test]
fn a_value_nested_as_deep_as_the_budget_allows_is_printed_without_a_crash() {
    let deep = |levels: u32, use_it: &str| {
        let repo = project();
        repo.write(
            ".cigen/lib/deep.star",
            &format!("v = []\nfor i in range({levels}):\n    v = [v]\n"),
        )
        .write(
            ".cigen/deep.star",
            &format!(
                "load(\"//lib/deep.star\", deep = \"v\")\n{use_it}\n\
                 cigen.command(\"size\", run = \"echo %d\" % len(s))\n"
            ),
        );
        repo.commit("deep");
        expand(&repo)
    };
    let config = deep(990000, "s = str(deep) + repr(deep)").unwrap();
    assert_eq!(config["commands"]["size"]["run"], "echo 3960004");
    let error = deep(5000, "s = str(deep == [deep])").unwrap_err();
    assert!(error.contains("Too many recursion levels"), "{error}");
    assert!(error.contains("\"line\": 2"), "{error}");
}

/// Where the address space is too small for the evaluator's full stack (`ulimit -v`, strict
/// overcommit), it evaluates on a smaller one instead of failing to start.
#[cfg(target_os = "linux")]
#[test]
fn the_evaluator_starts_where_its_full_stack_cant_be_reserved() {
    let repo = project();
    repo.write(
        ".cigen/jobs.star",
        "cigen.command(\"hi\", run = \"echo hi\")\n",
    );
    repo.commit("star");
    let cigen = support::cigen_std();
    let mut shell = std::process::Command::new("sh");
    shell
        .arg("-c")
        .arg("ulimit -v 786432 && exec \"$0\" expand --format json")
        .arg(cigen.get_program())
        .current_dir(repo.path());
    for (name, value) in cigen.get_envs() {
        match value {
            Some(value) => shell.env(name, value),
            None => shell.env_remove(name),
        };
    }
    let output = shell.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let config: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(config["commands"]["hi"]["run"], "echo hi");
}

/// A file too big to read whole is the memory error, at the `repo.read` line, even though the
/// evaluator stops while cigen is still sending it the file.
#[test]
fn a_file_too_big_to_read_is_a_memory_error() {
    let repo = project();
    repo.write("big.txt", &"x".repeat(160 << 20)).write(
        ".cigen/big.star",
        "n = 1\ns = repo.read(\"big.txt\")\ncigen.command(\"n\", run = \"echo %d\" % len(s))\n",
    );
    repo.commit("big");
    let error = expand(&repo).unwrap_err();
    assert!(
        error.contains("starlark_error") && error.contains("pass the 256 MiB"),
        "{error}"
    );
    assert!(error.contains("\"line\": 2"), "{error}");
    assert!(!error.contains("stopped answering"), "{error}");
}

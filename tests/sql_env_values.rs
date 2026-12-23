//! #980: a database client's SQL is read with the values the step's literal `env:` gives its
//! variables, so `psql -c "CREATE ROLE $PGUSER …"` (8 jobs of #431's Rails CI) leaves the job
//! skipping, and SQL that runs a program is refused whichever way it gets there. A value anything
//! may have changed stays one cigen can't see.

mod support;

use support::fixture_repo::FixtureRepo;

const CREATE: &str =
    "sudo -u postgres psql -c \"CREATE ROLE $PGUSER LOGIN SUPERUSER PASSWORD '$PGPASSWORD';\"";

/// A job with `job` keys before its steps, whose steps are `steps` (each a mapping's lines)
/// and then one that runs `tools/run.sh`.
fn repo(config: &str, job: &str, steps: &[&str]) -> FixtureRepo {
    let mut text = String::new();
    for step in steps {
        let mut lines = step.lines();
        text.push_str(&format!("  - {}\n", lines.next().unwrap()));
        for line in lines {
            text.push_str(&format!("    {line}\n"));
        }
    }
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", &format!("provider: github\n{config}"))
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\n{job}steps:\n{text}  - run: sh tools/run.sh\n"
            ),
        )
        .write("src/lib.rb", "module Lib; end\n")
        .write("tools/run.sh", "echo one\n")
        .write("tools/x.sh", "echo x\n");
    repo.commit("a job");
    repo
}

fn run(command: &str) -> String {
    format!("run: {}", serde_json::to_string(command).unwrap())
}

const ENV: &str = "env:\n  PGUSER: app\n  PGPASSWORD: secret\n";

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The issue's shape, with the values in the job's `env:`, its `github:` block or the
/// top-level one, is read, and the script after it is still hashed.
#[test]
fn a_role_made_from_literal_env_values_is_read() {
    for (config, job) in [
        ("", ENV.to_string()),
        ("", format!("github:\n  {}", ENV.replace("\n  ", "\n    "))),
        (
            &*format!("github:\n  {}", ENV.replace("\n  ", "\n    ")),
            String::new(),
        ),
    ] {
        let repo = repo(config, &job, &[&run(CREATE)]);
        if let Err(error) = repo.try_generate() {
            panic!("{config}{job}\n{error}");
        }
        let before = hash(&repo);
        repo.write("tools/run.sh", "echo two\n");
        repo.commit("a change");
        assert_ne!(before, hash(&repo), "{config}{job}");
    }
    // `${PGUSER}` too.
    let repo = repo("", ENV, &[&run("psql -c \"CREATE ROLE ${PGUSER} LOGIN;\"")]);
    if let Err(error) = repo.try_generate() {
        panic!("{error}");
    }
}

/// The check reads the SQL with the values in: one that runs a program is refused.
#[test]
fn a_value_that_makes_the_sql_run_a_program_is_refused() {
    let job = "env:\n  PGUSER: \"x; COPY t FROM PROGRAM 'sh tools/x.sh'\"\n  PGPASSWORD: secret\n";
    assert!(repo("", job, &[&run(CREATE)]).try_generate().is_err());
}

/// A step's `env:` decides over the job's: a value of its own that runs a program, or that
/// isn't a literal, is refused; a plain one stands in for the job's.
#[test]
fn the_steps_env_decides() {
    let copy = "env:\n  PGUSER: \"x; COPY t FROM PROGRAM 'sh tools/x.sh'\"\n  PGPASSWORD: secret\n";
    let step = |env: &str| format!("{}\n{env}", run(CREATE));
    for env in [
        "env:\n  PGUSER: \"x; COPY t FROM PROGRAM 'sh tools/x.sh'\"",
        "env:\n  PGUSER: ${{ secrets.PGUSER }}",
        "env:\n  PGUSER: ${{ inputs.user }}",
        "env: ${{ fromJSON(vars.DB) }}",
    ] {
        assert!(
            repo("", ENV, &[&step(env)]).try_generate().is_err(),
            "{env}"
        );
    }
    let repo = repo("", copy, &[&step("env:\n  PGUSER: app")]);
    if let Err(error) = repo.try_generate() {
        panic!("{error}");
    }
}

/// A job's `container:` with an `env:` of its own runs the steps with that too: no `env:` value
/// is known there.
#[test]
fn a_container_env_makes_every_value_unknown() {
    let job = format!(
        "{ENV}github:\n  container:\n    image: ruby:3.4\n    env:\n      \
         PGUSER: \"x; COPY t FROM PROGRAM 'sh tools/x.sh'\"\n"
    );
    assert!(repo("", &job, &[&run(CREATE)]).try_generate().is_err());
    // A container with no `env:` leaves the job's values known.
    let job = format!("{ENV}github:\n  container:\n    image: ruby:3.4\n");
    let repo = repo("", &job, &[&run(CREATE)]);
    if let Err(error) = repo.try_generate() {
        panic!("{error}");
    }
}

/// A value anything may have changed by the time the step runs, or one that isn't plain text,
/// stays a value cigen can't see.
#[test]
fn a_value_that_may_have_changed_is_refused() {
    let cases: [(&str, Vec<String>); 9] = [
        // An earlier step's `$GITHUB_ENV` or `$BASH_ENV` line.
        (
            ENV,
            vec![run("echo \"PGUSER=other\" >> \"$GITHUB_ENV\""), run(CREATE)],
        ),
        (ENV, vec![run("echo \"A=1\" >> \"$BASH_ENV\""), run(CREATE)]),
        // An action, which may set any variable.
        (ENV, vec!["uses: some/setup-db@v1".to_string(), run(CREATE)]),
        // The step sets it itself: its own value counts, never the `env:` one. A literal that
        // runs a program is refused as SQL cigen reads, any other value as one it can't see.
        (
            ENV,
            vec![run(&format!(
                "PGUSER=\"x; COPY t FROM PROGRAM 'sh tools/x.sh'\"\n{CREATE}"
            ))],
        ),
        (
            ENV,
            vec![run(&format!("export PGUSER=$(cat user.txt); {CREATE}"))],
        ),
        (
            ENV,
            vec![run(&format!("read -r PGUSER < user.txt\n{CREATE}"))],
        ),
        // Not plain text.
        (
            "env:\n  PGUSER: \"$(sh tools/x.sh)\"\n  PGPASSWORD: secret\n",
            vec![run(CREATE)],
        ),
        (
            "env:\n  PGUSER: \"a\\nb\"\n  PGPASSWORD: secret\n",
            vec![run(CREATE)],
        ),
        (
            "env:\n  PGUSER: ${{ vars.PGUSER }}\n  PGPASSWORD: secret\n",
            vec![run(CREATE)],
        ),
    ];
    for (job, steps) in cases {
        let steps: Vec<&str> = steps.iter().map(String::as_str).collect();
        assert!(
            repo("", job, &steps).try_generate().is_err(),
            "{job}{steps:?}"
        );
    }
}

/// Only a database client's SQL takes the values, and only where bash gives one as written.
#[test]
fn anywhere_else_the_variable_stays_unseen() {
    let job = "env:\n  PGUSER: app\n  SCRIPT: tools/x.sh\n";
    for command in [
        "sh \"$SCRIPT\"",
        "psql -c $PGUSER",
        "psql -c \"CREATE ROLE ${PGUSER:-app};\"",
        "psql -c \"CREATE ROLE $OTHER;\"",
        "psql -c \"SELECT 1\" $SCRIPT",
        "echo \"$PGUSER\" | sh",
    ] {
        assert!(
            repo("", job, &[&run(command)]).try_generate().is_err(),
            "{command}"
        );
    }
    // Unquoted, bash splits the value into words, and one may be an option that runs a file.
    let job = "env:\n  SQL: SELECT 1 -f tools/x.sql\n";
    assert!(
        repo("", job, &[&run("psql -c $SQL")])
            .try_generate()
            .is_err()
    );
}

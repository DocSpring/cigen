//! The steps a module adds aren't read by the strict shell grammar: their text is cigen's own,
//! and every parameter that reaches it is checked as a plain value when the config is
//! generated. The same text in a job's own step is still read, and refused.

use crate::support;

use support::fixture_repo::FixtureRepo;
use support::working_directory::always_runs_warning;

const RUBY: &[(&str, &str)] = &[
    ("Gemfile", "source 'https://rubygems.org'\n"),
    ("Gemfile.lock", "GEM\n"),
    (".ruby-version", "3.4.1\n"),
    ("src/lib.rb", "x\n"),
];

fn repo(job: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    for (path, contents) in RUBY {
        repo.write(path, contents);
    }
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(".cigen/workflows/ci/jobs/test.yml", job);
    repo
}

/// The ruby module writes `$GITHUB_ENV` with a value that expands `$PWD`, which a job's own step
/// may do too; it also writes `$BASH_ENV` on CircleCI. Neither makes the job always run.
#[test]
fn a_modules_own_steps_keep_the_job_skipping() {
    let job = "image: ubuntu-latest\ninputs: \"src/**\"\nmodules: [ruby]\nsteps:\n  - run: bundle exec rake\n";
    assert_eq!(always_runs_warning(&repo(job)), None);
}

/// The services module's wait step counts with `$((…))` and picks its host with an expression,
/// both of which the grammar refuses in a job's own step. It keeps the job skipping.
#[test]
fn a_services_modules_own_steps_keep_the_job_skipping() {
    let job = "image: cimg/base:current\ninputs: \"src/**\"\nmodules:\n  - services: { postgres: \"17\" }\nsteps:\n  - run: psql -c 'select 1'\n";
    assert_eq!(always_runs_warning(&repo(job)), None);
}

/// A module placed among the job's own steps (`- modules:`) is left out where it lands, and
/// the job's own steps on either side of it are still read.
#[test]
fn a_placed_modules_steps_keep_the_job_skipping() {
    let job = "image: cimg/base:current\ninputs: \"src/**\"\nmodules:\n  - services: { postgres: \"17\" }\nsteps:\n  - run: echo one\n  - modules: [services]\n  - run: psql -c 'select 1'\n";
    assert_eq!(always_runs_warning(&repo(job)), None);
}

/// An own step after a placed module, which cigen can't read, still makes the job always run.
#[test]
fn an_own_step_after_a_placed_module_is_still_read() {
    let job = "image: cimg/base:current\ninputs: \"src/**\"\nmodules:\n  - services: { postgres: \"17\" }\nsteps:\n  - run: echo one\n  - modules: [services]\n  - run: echo \"X=$OTHER\" >> \"$GITHUB_ENV\"\n";
    let warning = always_runs_warning(&repo(job)).expect("a warning");
    assert!(
        warning.contains("`$GITHUB_PATH` or `$BASH_ENV`"),
        "{warning}"
    );
}

/// The same kind of write in the job's own step, with a value cigen can't read, is refused.
#[test]
fn the_same_text_in_a_jobs_own_step_is_still_read() {
    let job = "image: ubuntu-latest\ninputs: \"src/**\"\nmodules: [ruby]\nsteps:\n  - run: echo \"BUNDLE_PATH=$OTHER/vendor\" >> \"$GITHUB_ENV\"\n";
    let warning = always_runs_warning(&repo(job)).expect("a warning");
    assert!(
        warning.contains("`$GITHUB_PATH` or `$BASH_ENV`"),
        "{warning}"
    );
}

/// A parameter holding shell syntax never reaches a module's step: generate refuses it.
#[test]
fn a_parameter_holding_shell_syntax_is_refused_at_generate() {
    for module in [
        "{ ruby: { without: ['x; cd ..'] } }",
        "{ ruby: { path: 'x; cd ..' } }",
        "{ ruby: { save_branch: 'x; cd ..' } }",
    ] {
        let job = format!(
            "image: ubuntu-latest\ninputs: \"src/**\"\nmodules: [{module}]\nsteps:\n  - run: bundle exec rake\n"
        );
        let repo = repo(&job);
        std::fs::create_dir_all(repo.path().join("x; cd ..")).unwrap();
        let output = support::cigen()
            .current_dir(repo.path())
            .args(["generate", "--config", ".cigen"])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{module}: {stderr}");
        assert!(
            stderr.contains("because it goes into a shell command"),
            "{module}: {stderr}"
        );
    }
}

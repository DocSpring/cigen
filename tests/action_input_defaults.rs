//! #649: a local composite action's input default may name a script (`default: sh tools/a.sh`,
//! `run: ${{ inputs.cmd }}`). cigen reads the action's steps with the caller's literal `with:`
//! value, or else the input's literal default, put in (#729), so the script is hashed and
//! editing it makes the job run. A value cigen can't see there is refused.

mod support;

use support::fixture_repo::FixtureRepo;

/// A job that runs the local action `x`, whose `inputs` and one `run` are given, called with
/// `with` (YAML lines under the step, or nothing).
fn repo(inputs: &str, run: &str, with: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: ['src/**']\nsteps:\n  - uses: actions/checkout@v4\n  \
                 - uses: ./.github/actions/x\n{with}"
            ),
        )
        .write(
            ".github/actions/x/action.yml",
            &format!(
                "inputs:\n{inputs}runs:\n  using: composite\n  steps:\n    - run: {run}\n      \
                 shell: bash\n"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n")
        .write("tools/a.sh", "echo a\n")
        .write("tools/b.sh", "echo b\n");
    repo.commit("a job");
    repo
}

fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// Whether editing `path` moves the job's hash.
fn moves(repo: &FixtureRepo, path: &str) -> bool {
    let before = hash(repo);
    repo.write(path, "echo changed\n");
    repo.commit("an edit");
    before != hash(repo)
}

const SCRIPT: &str = "  script:\n    default: tools/a.sh\n";

/// The issue's shape, and a default given as an argument, quoted or not: the job is read, and
/// editing the script the default names makes it run.
#[test]
fn a_script_an_input_default_names_is_hashed() {
    for (inputs, run) in [
        ("  cmd:\n    default: sh tools/a.sh\n", "${{ inputs.cmd }}"),
        (SCRIPT, "sh ${{ inputs.script }}"),
        (SCRIPT, "bash \"${{ inputs.script }}\""),
    ] {
        let repo = repo(inputs, run, "");
        if let Err(error) = repo.try_generate() {
            panic!("{run}\n{error}");
        }
        assert!(moves(&repo, "tools/a.sh"), "{run}");
    }
}

/// The caller's `with:` replaces the default: its script is hashed, and the default's isn't.
#[test]
fn a_with_value_is_read_in_place_of_the_default() {
    let with = "    with:\n      script: tools/b.sh\n";
    let repo = repo(SCRIPT, "sh ${{ inputs.script }}", with);
    if let Err(error) = repo.try_generate() {
        panic!("{error}");
    }
    assert!(moves(&repo, "tools/b.sh"));
    assert!(!moves(&repo, "tools/a.sh"));
}

/// A default or a `with:` value cigen can't see where it may name a script is refused.
#[test]
fn a_value_cigen_cant_see_is_refused() {
    for (inputs, with) in [
        ("  script:\n    default: ${{ github.ref }}\n", ""),
        ("  script:\n    default: $(cat tools/list)\n", ""),
        ("  script:\n    default: \"`cat tools/list`\"\n", ""),
        (SCRIPT, "    with:\n      script: ${{ github.head_ref }}\n"),
        (SCRIPT, "    with:\n      script: ${{ inputs.other }}\n"),
        (SCRIPT, "    with:\n      script: $(cat tools/list)\n"),
        ("  script:\n    required: true\n", ""),
    ] {
        let repo = repo(inputs, "sh ${{ inputs.script }}", with);
        assert!(repo.try_generate().is_err(), "{inputs}{with}");
    }
}

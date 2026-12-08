//! #390, rechecked on 0.3.0's report: the two local composite actions of a Node monorepo, with
//! every feature of their metadata and scripts that cigen reads for paths (quoted `using:`,
//! several inputs in a step's `env:`, a literal `env:` value, no `#!` line in one script, bash
//! arrays, `$(pwd)`, `[[ ]]`, `${NAME:-}`, comments). 0.3.0 predates #419 and never placed the
//! action path; on main the job can skip, and its hash moves when the script its action runs
//! changes, and only then.

mod support;

use std::os::unix::fs::PermissionsExt;
use support::fixture_repo::FixtureRepo;

const API_ACTION: &str = "name: 'Run API tests'
description: 'Run api tests'
inputs:
  dbOptions:
    description: 'Database options'
    required: true
  runEE:
    description: 'Should run EE or CE tests'
  jestOptions:
    description: 'Jest options'
runs:
  using: 'composite'
  steps:
    - run: $GITHUB_ACTION_PATH/script.sh
      env:
        # A comment about the heap.
        NODE_OPTIONS: --max-old-space-size=8192
        DB_OPTIONS: ${{ inputs.dbOptions }}
        RUN_EE: ${{ inputs.runEE }}
        JEST_OPTIONS: ${{ inputs.jestOptions }}
      shell: bash
";

/// No `#!` line: the `.sh` name makes it a shell script.
const API_SCRIPT: &str = "## disable EE if options not set
if [[ -z \"$RUN_EE\" ]]; then
  export STRAPI_DISABLE_EE=true
else
  export STRAPI_DISABLE_LICENSE_PING=true
fi

export ENV_PATH=\"$(pwd)/test-apps/api/.env\"

opts=($DB_OPTIONS)
jestOptions=($JEST_OPTIONS)

node --test tests/scripts/one.test.js || exit 1
yarn run test:generate-app --appPath=test-apps/api \"${opts[@]}\" || exit 1
echo reached
yarn run test:api \"${jestOptions[@]}\"
";

const E2E_ACTION: &str = "name: 'Run e2e tests'
description: 'Run e2e tests'
inputs:
  runEE:
    description: 'Should run EE or CE e2e tests'
  disableLicensePing:
    description: 'Keep the license offline. Only used when runEE is true.'
    default: 'true'
  jestOptions:
    description: 'Jest options'
  domains:
    description: 'Restrict the run to these test domains (space separated).'
    default: ''
runs:
  using: 'composite'
  steps:
    - run: $GITHUB_ACTION_PATH/script.sh
      env:
        RUN_EE: ${{ inputs.runEE }}
        DISABLE_LICENSE_PING: ${{ inputs.disableLicensePing }}
        JEST_OPTIONS: ${{ inputs.jestOptions }}
        DOMAINS: ${{ inputs.domains }}
        FEATURE_PREVIEW: true
      shell: bash
";

const E2E_SCRIPT: &str = "#!/usr/bin/env bash
## Explicit editions for the whole run.
if [[ \"${RUN_EE:-}\" == \"true\" ]]; then
  export E2E_EDITION=ee
  if [[ \"${DISABLE_LICENSE_PING:-true}\" == \"true\" ]]; then
    export STRAPI_DISABLE_LICENSE_PING=true
  fi
else
  export E2E_EDITION=ce
fi

jestOptions=($JEST_OPTIONS)

domainArgs=()
if [[ -n \"${DOMAINS:-}\" ]]; then
  # shellcheck disable=SC2206 # deliberate word splitting
  domainArgs=(--domains ${DOMAINS})
fi

echo reached
yarn test:e2e --setup --concurrency=2 \"${domainArgs[@]}\" -- \"${jestOptions[@]}\"
";

/// A repository with both actions, the job using `used` with its inputs, generated.
fn repo(used: &str) -> FixtureRepo {
    let repo = FixtureRepo::new();
    repo.write(".cigen/config.yml", "provider: github\n")
        .write(
            ".cigen/workflows/ci/jobs/test.yml",
            &format!(
                "image: ubuntu-latest\ninputs: \"src/**\"\nsteps:\n  - uses: ./.github/actions/{used}\n    with:\n      runEE: 'true'\n      jestOptions: --shard=1/4\n  - name: Run tests\n    run: echo testing\n"
            ),
        )
        .write("src/lib.rs", "pub fn one() {}\n");
    for (path, text) in [
        ("run-api-tests/action.yml", API_ACTION),
        ("run-api-tests/script.sh", API_SCRIPT),
        ("run-e2e-tests/action.yml", E2E_ACTION),
        ("run-e2e-tests/script.sh", E2E_SCRIPT),
    ] {
        write_action_file(&repo, path, text);
    }
    repo.generate();
    repo
}

fn write_action_file(repo: &FixtureRepo, path: &str, text: &str) {
    let path = format!(".github/actions/{path}");
    repo.write(&path, text);
    if path.ends_with(".sh") {
        let full = repo.path().join(&path);
        std::fs::set_permissions(&full, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// `cigen hash --job test` in `repo`.
fn hash(repo: &FixtureRepo) -> String {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["hash", "--job", "test"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// `validate`'s `job_never_skips` warnings.
fn never_skips(repo: &FixtureRepo) -> Vec<String> {
    let output = support::cigen()
        .current_dir(repo.path())
        .args(["validate", "--format", "json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    report["warnings"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|warning| warning["code"] == "job_never_skips")
        .map(|warning| warning.to_string())
        .collect()
}

/// The job can skip; its hash holds on an unrelated commit and on the other action's script,
/// and moves when its own script changes. Through `cigen hash`, since mockci doesn't pass a
/// local action its inputs.
fn skips_and_reruns(used: &str, other: &str) {
    let repo = repo(used);
    repo.commit("initial");
    assert_eq!(never_skips(&repo), Vec::<String>::new());
    let first = hash(&repo);
    repo.write("README.md", "unrelated\n");
    repo.commit("unrelated");
    assert_eq!(
        hash(&repo),
        first,
        "an unrelated commit must leave the hash"
    );
    write_action_file(
        &repo,
        &format!("{other}/script.sh"),
        "echo another action\n",
    );
    repo.commit("other action");
    assert_eq!(
        hash(&repo),
        first,
        "the other action's script must leave the hash"
    );
    write_action_file(&repo, &format!("{used}/script.sh"), "echo reached again\n");
    repo.commit("own script");
    assert_ne!(
        hash(&repo),
        first,
        "a change to the script the action runs must move the hash"
    );
}

#[test]
fn the_api_test_action_skips_and_reruns_on_its_script() {
    skips_and_reruns("run-api-tests", "run-e2e-tests");
}

#[test]
fn the_e2e_test_action_skips_and_reruns_on_its_script() {
    skips_and_reruns("run-e2e-tests", "run-api-tests");
}

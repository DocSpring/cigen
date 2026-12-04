# mockci

`crates/mockci` (package `cigen-mockci`, not published) is a small GitHub Actions simulator for testing the workflows
cigen generates. It exists because golden files only prove the output didn't change: they can't tell you that a
skip-cache key is a constant string, or that a job skips after its inputs changed. mockci runs the output and shows
what GitHub would do with it.

## What it does

- **Real work:** each run clones the repository at the event's commit, runs `run:` steps with the shell GitHub would
  use (`bash -e {0}` by default, `bash --noprofile --norc -eo pipefail {0}` for `shell: bash`, `sh -e {0}`), and
  reads `GITHUB_OUTPUT`, `GITHUB_ENV` and `GITHUB_PATH`, heredoc values included. Steps run on the host; `container:`
  is recorded but not used.
- **Expressions:** `${{ }}` in `run`, `with`, `env`, step names and job outputs; `if:` with or without the wrapper, the
  implicit `success()`, and the status functions; GitHub's loose equality and truthiness; `contains`, `startsWith`,
  `endsWith`, `format`, `join`, `toJSON`, `fromJSON`, `hashFiles`.
- **Jobs:** `needs` order, `needs.<job>.result` and outputs, job `if:`, a job skipped when a job it needs didn't
  succeed, `continue-on-error` on steps and jobs, `defaults.run.shell`.
- **Triggers:** `on:` as a string, list or mapping, with `branches` and `branches-ignore` filters.
- **The cache service** (`src/cache.rs`), as `actions/cache` sees it: lookups search the run's ref, then a pull
  request's base branch, then the default branch, each by exact key, then prefix; `cache-hit` is `'true'` only for an
  exact match; entries are immutable; saves happen in a post step only when the job succeeded and the key wasn't an
  exact hit, and go to the run's own ref; entries unused for 7 days are evicted. `actions/cache/restore` and
  `actions/cache/save` work too.
- **Artifacts:** `actions/upload-artifact` (a file as itself, a directory's contents, hidden files under a directory
  left out unless `include-hidden-files: true`) and `actions/download-artifact` by name, within a run.
- **Tools in the image:** `Simulator::provide_file` places a file in the workspace after every checkout, the way a
  prebuilt runner image would provide a tool. `Simulator::provide_command` puts a command first on every step's `PATH`
  (a fake `rustup` that records how it was called), the way a runner image provides its tools. `Simulator::runner_env`
  sets an environment variable for every step, the way a runner's own environment would. The skip tests point
  `CIGEN_RELEASE_URL` at a fake release on disk (`tests/support/release.rs`), so the generated install step downloads
  cigen and checks its checksum as it would from GitHub.
- **A record:** every run, job, step (with its log), cache lookup and save, and artifact goes into SQLite. Set
  `MOCKCI_KEEP=1` to keep the state directory (it prints the path) and open `mockci.sqlite` with `sqlite3`.

## Strictness

mockci fails instead of guessing, so a test can't pass because something was silently ignored:

- unknown keys at the workflow, job or step level (it would have caught `environment:` emitted as `env:` the other way
  round);
- a `runs-on` that looks like a container image (`ubuntu:latest`);
- `needs` naming a job that doesn't exist, or a cycle;
- an `if:` with text outside `${{ }}`, which GitHub treats as an always-true string;
- unknown inputs to the actions it simulates;
- any other action, unless the test stubs it with `Simulator::stub_action`;
- running a matrix job (they parse, so `workflow::load` can check any workflow), `paths` trigger filters, negated
  branch patterns and glob cache paths, which it doesn't model yet.

## Writing a scenario

`tests/skip_scenarios.rs` shows the pattern: build a throwaway repository with `tests/support/fixture_repo.rs`, run
`cigen generate` in it, commit, then run the workflow in a `Simulator` and assert on the `RunReport`. Change files,
commit, advance the clock with `advance_days`, and run again: the cache and the record carry over between runs.

```rust
let mut sim = Simulator::new(repo.path())?;
sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
let run = sim.run(".github/workflows/ci.yml", &Event::Push { branch: "main".into(), sha })?;
assert!(run.job("test").ran("Run tests"), "{run}");
```

`cigens_own_workflows_are_well_formed` runs the strict parser over cigen's own `.github/workflows/`.

Printing a `RunReport` shows every step's result and log, and every cache event, so put it in assertion messages.

When you touch hashing, cache keys or skip conditions, add a scenario that changes an input and asserts the job runs.
Check that a new scenario can fail: break the code it protects and watch it go red. With the constant skip-cache key
put back, four of the scenarios fail.

## Not modelled yet

Matrices, `paths` filters, fork permissions and secrets, cache size limits, concurrency groups, reusable workflows,
services, and CircleCI. A conformance job that runs the same scenarios on GitHub Actions and Blacksmith, to keep
mockci honest, is planned in [DIRECTION.md](DIRECTION.md).

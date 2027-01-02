# mockci

`crates/mockci` (package `cigen-mockci`, not published) is a small GitHub Actions and CircleCI simulator for testing
the config cigen generates. It exists because golden files only prove the output didn't change: they can't tell you that a
skip-cache key is a constant string, or that a job skips after its inputs changed. mockci runs the output and shows
what GitHub would do with it.

## What it does

- **Real work:** each run clones the repository at the event's commit, runs `run:` steps with the shell GitHub would use
  (`bash -e {0}` by default, `sh -e {0}` by default in a container job, `bash --noprofile --norc -eo pipefail {0}` for
  `shell: bash`, `sh -e {0}`), and reads `GITHUB_OUTPUT`, `GITHUB_ENV` and `GITHUB_PATH`, heredoc values included. Steps
  run on the host; `container:` is recorded but not used. `runner.environment` is `self-hosted`, so a step held to
  GitHub's own machines (cigen's `runner_speedups` step) is skipped. A `windows-*` runner label makes `runner.os` and `RUNNER_OS`
  say `Windows` (`macos-*` and
  `xcode-*`: `macOS`), and a `-arm` label, a macOS one from 14 on (not `-intel` or `-large`), or a self-hosted `ARM64` label makes `runner.arch` and
  `RUNNER_ARCH` say `ARM64` (otherwise `X64`, `Job::runner_arch`); its steps still run on the host, `shell: bash` in bash as Git Bash would, and a run step with no `shell:`
  of its own or from `defaults.run`, which GitHub would run with PowerShell, is refused. Its `actions/checkout` clones
  with `core.autocrlf=true`, as GitHub's Windows images set it, so text files have CRLF unless `.gitattributes` says
  otherwise. A Windows job's workspace is `D/a/repo/repo` under its directory, as on GitHub's image, and its `PATH`
  has a `cygpath` that prints POSIX paths as they are. A macOS job's `PATH` has `gtar`, the host's GNU tar, and a
  `tar` that refuses `--skip-old-files`, as bsdtar does. A Windows `actions/cache` finds a Linux or macOS entry only
  with `enableCrossOsArchive` (the version adds `windows-only` otherwise). A `~/` path saved by a hosted Linux or macOS
  job lands three folders above a Windows workspace, as `actions/cache` stores it relative to the workspace. Any other
  job's entry lands in an unread folder on Windows and macOS (`Cache::landing`). Each job, and each attempt of it,
  gets its own empty `HOME`, like a fresh hosted runner, with
  `CARGO_HOME` and `RUSTUP_HOME` still pointing at the host's Rust toolchain. `Simulator::shared_home()` gives every
  GitHub job of every run one home instead, as a self-hosted runner's persists, and returns it so a test can leave
  something there first. `runner.temp` is the job's `RUNNER_TEMP`.
- **Expressions:** `${{ }}` in `run`, `with`, `env`, step names and job outputs; `if:` with or without the wrapper, the
  implicit `success()`, and the status functions; GitHub's loose equality and truthiness; `contains`, `startsWith`,
  `endsWith`, `format`, `join`, `toJSON`, `fromJSON`, `hashFiles`; object filters (`needs.*.result`: an object's
  values or an array's items, then a property of each item that has it).
- **Jobs:** `needs` order, `needs.<job>.result` and outputs, job `if:`, `continue-on-error` on steps and jobs,
  `defaults.run.shell` and `defaults.run.working-directory`, each the job's, else the workflow's. A `run` step runs in
  its own `working-directory`, else that default, relative to `GITHUB_WORKSPACE` (`tests/mockci_working_directory.rs`).
  `defaults.run` refuses other keys, as GitHub does, and expressions, which GitHub evaluates but mockci doesn't yet.
  A job's implicit `success()` (and `failure()`) covers its whole dependency chain, as the docs
  say ("a failure or skip applies to all jobs in the dependency chain from the point of failure or skip onwards";
  "`failure()` returns true if any ancestor job fails"): a job with no status function is skipped when any ancestor,
  not only a job it needs directly, failed or was skipped, even if the jobs between succeeded under `always()`. A job
  with job-level `continue-on-error` that fails gives its dependents `needs.<job>.result == 'success'` (and `failure()`
  false), and the run concludes `success`, while its check run says `failure` (`JobReport::check_conclusion`). Observed
  in https://github.com/DocSpring/cigen/actions/runs/47341914933.
- **Background steps and step groups** (`src/job/background.rs`): a step with `background: true` (or an expression
  that is true when it starts), and `wait:`, `wait-all:`, `cancel:` and `parallel:`, as GitHub's workflow syntax
  documents them. A background step's result reaches the job only at a `wait` or `wait-all` that includes it: its
  outputs and `steps.<id>` context, its `GITHUB_ENV` and `GITHUB_PATH`, and its failure, which fails that wait step
  (unless the background step has `continue-on-error`). An implicit `wait-all` runs before the post steps, so a
  background failure nothing waited for still fails the job. `parallel:` runs its steps as background steps, then
  waits for them; its own report is named `Run <n> steps in parallel`. mockci runs a background step's work at the
  wait that includes it, not when it starts, with the scope, environment and `PATH` the job had when it started, on a
  copy of the workspace and `HOME` as they were then (`src/job/snapshot.rs`): on GitHub it runs beside later steps, so
  neither side can count on what the other does before the wait. In mockci a later step that reads its files, or a
  server it starts, fails, and so does the background step if it reads what a later step or another background step
  (`parallel:` included) wrote, where GitHub would race. At the wait, what it changed merges back into the job's files;
  a path both it and the job changed fails it, naming the path, and none of what it changed merges back: the job's
  files stay as they were (`continue-on-error` doesn't hide that). So does a directory one side removed, or replaced
  with a file, while the other changed something in it. A background server the job's steps use can't be simulated.
  `cancel:` runs a step not yet waited for and stops it where GitHub would: once it has run as long as it had been
  running when the cancel came, its process group gets `SIGTERM`, then `SIGKILL` 3 seconds later. One that ended
  before the cancel keeps its result (a failure fails the cancel step); one still running then counts as cancelled,
  even if it exits within the grace period (a `trap` on `TERM` that cleans up runs), its files kept but not its
  outputs or environment. A cancel of a step already waited for leaves it as it ended, failure included. A cancelled
  run or timed-out job cancels its pending background steps without running their work, even a step that would have
  finished before the timeout on GitHub. A background step's own `timeout-minutes` running out
  (`Simulator::time_out_during` naming the background step) lets the steps after it run, and fails it at the wait that
  includes it, with GitHub's timeout message; its work never runs. Processes a step leaves running (`cmd &`) live on
  for the steps after it and are killed when the job ends, as GitHub's runner kills them: mockci records every run
  step's process group and sends each `SIGKILL` then. Costs and gaps of this model: each background step copies the
  whole workspace and `HOME` (a 200 MB workspace of 20,000 files took 13.6 s against 1.6 s without the copy); a race
  where both sides only read isn't detected; a process the step starts with `setsid` leaves its process group, so it
  outlives a cancel and the job's end; since every step runs in its own process group, Ctrl-C on the test run doesn't
  reach a step's processes; GitHub runs at most 10 background steps at once and queues the rest until one ends, which
  mockci doesn't model (each runs at its wait, so a step queued behind others on GitHub starts later there); and a
  background step that never ends hangs the run at its wait, as a foreground one does. A step that fails to run after
  starting a process (a bad `GITHUB_OUTPUT` line) has its process group killed at once, and the job keeps only the
  groups that still have a process when their step ends, so a group id reused since isn't killed.
  A `wait` or `cancel` naming a step that ran in the foreground or that its `if` skipped does nothing; one naming an
  id no step has had is an error. `background` takes `true`, `false`, `'true'`, `'false'` or an expression.
  `continue-on-error` is honoured on the background step (its failure doesn't fail the wait) and on the `wait` or
  `wait-all` step itself (a failure it brings in doesn't fail the job). Assumptions the docs don't state, where
  mockci errs strict: a step group refuses `if:` (`parallel:` included), any key but `name`, `id` and
  `continue-on-error` (`timeout-minutes` and `env` included), and a `parallel:` inside another.
  `tests/mockci_background_steps.rs`, `mockci_background_cancel.rs`, `mockci_background_files.rs` and
  `mockci_step_processes.rs` cover each rule.
- **Cancelling a run:** `Simulator::cancel_during(job, step)` cancels the run while that step runs, modelling what
  GitHub did with the same workflow in https://github.com/DocSpring/cigen/actions/runs/47341295798
  (`tests/mockci_cancel.rs` replays it). The running step ends `cancelled`; the job's later steps run only with
  `always()` or `cancelled()` (no `if`, `!cancelled()` and `failure()` are skipped), `job.status` is `cancelled`, and
  the job's result is `cancelled`. Jobs that haven't started yet run if their `if` has `always()` or `cancelled()`;
  every other one ends **`cancelled`, not skipped**, with no steps, so a gate that reads `needs.<job>.result` sees
  `cancelled`. Inside a job that starts after the cancel, a step's `cancelled()` is false (GitHub ran plain steps and
  skipped an `if: cancelled()` step there). The run concludes `cancelled`. "Re-run failed jobs" refuses a run with a
  cancelled job, since GitHub doesn't document which jobs it would run. GitHub re-evaluates a running job's `if` on
  cancel and force-stops it after 5 minutes; mockci cancels at once.
- **Timeouts:** `Simulator::time_out_during(job, step)` makes a `timeout-minutes` run out while that step runs,
  modelling https://github.com/DocSpring/cigen/actions/runs/47341295662 (`tests/mockci_timeouts.rs` replays it). The
  step's own `timeout-minutes` fails the step (`##[error]The action '<step>' has timed out after <n> minutes.`;
  `continue-on-error` makes its conclusion `success`), and the job goes on as after any failure. Otherwise the job's
  runs out: the step and the job end `cancelled`, and the job's later steps run only with `always()` or
  `cancelled()` (`job.status` is `cancelled`). The run isn't cancelled: jobs that need the timed-out job are skipped
  unless their `if` has `always()` or `!cancelled()`, and the run concludes `failure`. A job with job-level
  `continue-on-error` that times out reports `success` to the jobs that need it, as one that fails does (checked on
  GitHub); its check run is taken to say `cancelled`, which hasn't been checked. Only a step that starts can be
  stopped: interrupting (by cancel or time-out) a step its `if` skips is an error. `timeout-minutes` must be a number
  of minutes above 0 or an expression; mockci doesn't evaluate an expression there, so it can't time one out. GitHub's
  default 360-minute job timeout isn't modelled: a time-out where neither the step nor its job sets `timeout-minutes`
  is an error. Nothing is timed: mockci never stops a slow step.
- **Service containers** (`src/services.rs`): a job's `services` are parsed strictly (each needs an `image`; `ports`
  must be ports; `command` and `entrypoint` must be strings), and no container starts. Steps get the `job` context GitHub would: `job.container.id` only in a
  container job, and `job.services.<id>.ports` mapping each published container port to its host port (the one given
  in `5432:5432`, else the next free port from 32768, as Docker picks), so a step that finds a service by them sees
  what it would on a runner.
- **Triggers:** `on:` as a string, list or mapping, with `branches` and `branches-ignore` filters, matched as GitHub
  documents them by `crates/filterpattern` (in order, a `!` pattern excluding what an earlier one matched; no `!` in
  `branches-ignore`). Events are a push,
  a pull request, and a merge group (`Event::MergeGroup`), which runs on `refs/heads/gh-readonly-queue/<base>/pr-<n>-<sha>`
  and whose branch filters match its base branch, as a pull request's do. `Event::PullRequestTarget` runs as GitHub
  has run `pull_request_target` since 8 December 2025
  ([changelog](https://github.blog/changelog/2025-11-07-actions-pull_request_target-and-environment-branch-protections-changes/)): from the default branch (the event's `branch` and `sha`: the
  workflow file, `GITHUB_REF`, `GITHUB_SHA`, the cache scope and what a plain checkout gets), whatever the pull
  request's base, with secrets and OIDC tokens even for a fork's pull request. Its branch filters match the base;
  `github.head_ref`, `github.base_ref` and `github.event.pull_request` (`number`, `head.ref`, `head.sha`, `base.ref`)
  describe the pull request, so a step can build its head with `ref: ${{ github.event.pull_request.head.sha }}`. Any
  other trigger is `Event::OnBranch` (`issue_comment`, `schedule`, `workflow_run`, …), run from a branch you name,
  whose ref and cache scope are that branch's; branch filters on those are an error. Every event's payload
  (`github.event`) has `repository` (`default_branch`, `main` unless `Simulator::default_branch` names another, and
  `id`), and the pull request's fields where there is one. A merge group's has `merge_group.base_ref` (the full ref),
  and a `schedule` run's has `schedule`, the cron that started it: the one `Simulator::github_schedule` names (it
  must be one of the workflow's), or else the workflow's first. Jobs find it as JSON at `GITHUB_EVENT_PATH`
  (`$RUNNER_TEMP/_github_workflow/event.json`), as on GitHub.
- **`actions/checkout`** clones the repository and checks out the run's commit, or `ref` (a commit or a branch) when
  the step names one; a `ref` that doesn't exist fails the step. As the action does, a run of a branch's ref (a push,
  a merge group, a dispatch) checks its commit out on a local branch of the ref's name (`main`,
  `gh-readonly-queue/main/pr-…`) that tracks `origin/<the same name>`, so `git branch --show-current` and
  `git remote show origin` name it; a pull request, a tag or a named `ref` is
  detached. A second checkout in the same job fetches and checks
  out with `--force`, then cleans, as the action's `clean: true` does. `sparse-checkout` checks out only its
  patterns (cone mode, which keeps every file at the root, unless `sparse-checkout-cone-mode: false`), and a later
  checkout without it gets every file again. Its inputs are checked: `ref`, the sparse-checkout options, and
  `fetch-depth` (mockci clones the whole history), `fetch-tags`, `persist-credentials`, `clean`, `lfs`, `submodules`,
  `filter`, `show-progress`, `set-safe-directory` and `token`, which are ignored. `path` and `repository` are
  refused.
- **The cache service** (`src/cache.rs`), as `actions/cache` sees it: lookups search the run's ref, then a pull
  request's base branch, then the default branch (a merge group: its own ref, then the default branch), each by exact key, then prefix; `cache-hit` is `'true'` only for an
  exact match; entries are immutable; saves happen in a post step only when the job succeeded and the key wasn't an
  exact hit, and go to the run's own ref; entries unused for 7 days are evicted. Paths are relative to the workspace,
  or to the job's `HOME` when they start with `~/`. Symlinks are cached as symlinks, and a restore never writes through
  a symlink to outside the workspace or `HOME`. A save when none of its paths exists saves nothing and logs the
  action's warning ("Path Validation Error: … hence no cache is being saved"). `actions/cache/restore` and
  `actions/cache/save` work too. A restore that finds an entry it can't write (a home where `.cache` is a file) warns
  "Failed to restore", reports a miss and succeeds, as GitHub's action does.
  `lookup-only: true` sets the same outputs (`cache-hit` and `cache-matched-key` on a match, nothing on a miss, as the
  action's source does) and downloads nothing; it's recorded as a `lookup` event and, like a restore, counts as a use
  for eviction (GitHub doesn't document whether it does).
- **Artifacts:** `actions/upload-artifact` (a file as itself, a directory's contents, hidden files under a directory
  left out unless `include-hidden-files: true`, symlinks followed and broken ones left out, as its search does) and
  `actions/download-artifact` by name, within a run. Each attempt of a run can upload a name once, and a download takes
  the latest attempt that uploaded it. An empty name downloads every artifact of the run, each into a folder of its own
  under `path`, and passes when there are none, as GitHub's does. `path` may be in the job's workspace, its
  `RUNNER_TEMP` or its home. As the real action does, it branches on `github-token`: with
  one it goes through the Actions API for the run `run-id` names (`github.run_id` when left out), taking that run's
  latest attempt that uploaded the name, so the token must be live and read Actions, and a `run-id` that isn't a
  number (an empty one too) fails the step; `repository` can only be `mockci/repo`. Without a token it reads the
  current run, and a `run-id` naming another run is an error (the action would ignore it). `Simulator::
expire_artifacts(run_id)` forgets a run's artifacts, as their retention ending does. `tests/mockci_download_run.rs`
  covers it.
- **The Actions API** (`crates/mockci/src/api.rs`, `api_runs.rs`): every job's `GITHUB_API_URL` (and
  `github.api_url`) points at a local fake, so nothing a job runs reaches GitHub's. It serves
  `GET /repos/mockci/repo/actions/workflows/{file or id}/runs` (and `/repositories/<id>/...`) from the record, newest
  first, as strict as GitHub or stricter:
  - Filters: `event`, `head_sha`, `per_page` (at most 100) and `page`, percent-decoded. Any other parameter
    (`status`, `branch`, ...) or a repeated one is a 400 saying mockci doesn't model it, never ignored.
  - A workflow that isn't at the default branch and never ran is 404, as on GitHub.
  - The `Link` header has absolute URLs that keep every filter: `prev` and `first` after page 1, `next` and `last`
    before the last.
  - Run objects carry `id`, `workflow_id`, `run_number`, `path`, `event`, `head_sha`, `head_branch`, `status`,
    `conclusion`, `run_attempt`, `created_at`, `run_started_at`, `pull_requests` (`[]`), `url`, `html_url`, and
    `repository` and `head_repository` with `id` and `full_name`: no other field. A run still going, or being
    re-run, is `in_progress` with no conclusion; a fork's pull request has the fork as `head_repository`; a workflow
    its event didn't trigger has no run.
  - Each job gets a token (`github.token`, `secrets.GITHUB_TOKEN`) that works while the job runs. Without
    `actions: read` (its own `permissions`, or the workflow's) the API answers 403, and an unknown token or none
    gets 401: mockci models a private repository. With no `permissions` anywhere, the repository's setting decides:
    GitHub's restricted default (no `actions`), or `Simulator::default_token_permissions(TokenDefault::Permissive)`.
  - Tests shape the answers with `Simulator::api_status` (every request fails with a status), `api_page_size`,
    `api_extra_run` (a run object GitHub would never list here, to test a client's defensive checks) and
    `api_in_progress`, `api_body` (a 200 whose body is given as it is, such as one that isn't JSON) and `api_stall`
    (a wait before each answer). `tests/mockci_runs_api.rs` covers it.
- **Attempts and re-runs:** `Simulator::rerun_all(&run)` and `Simulator::rerun_failed(&run)` make the next attempt of a
  run, as the run page's buttons do: the same event, commit and ref, with `github.run_attempt` and `GITHUB_RUN_ATTEMPT`
  one higher. "Re-run failed jobs" runs the failed jobs and every job that depends on them; the others keep their
  results and outputs, and the jobs that run again use them. A run that never started, or has no failed job, can't be
  re-run that way. Job-level `if:` sees the `github` context, so `if: github.run_attempt != '1'` works.
- **Checks:** `RunReport::checks()` and `Checks::from_runs(&[...])` give what branch protection sees for a commit: each
  check run by name (a job's `name:`, or its id) as `Success`, `Skipped`, `Failure`, `Cancelled` or `Pending` (nothing reported it,
  such as a workflow that didn't start). A later run's check of a name replaces an earlier one's. `Checks::satisfies`
  counts `Skipped` as passing, as GitHub does, which is why a scenario should assert a required check is never
  skipped.
- **OIDC tokens:** a job whose `permissions` (its own, or the workflow's if it sets none) include `id-token: write`, or
  are `write-all`, gets `ACTIONS_ID_TOKEN_REQUEST_URL` and `ACTIONS_ID_TOKEN_REQUEST_TOKEN`, as on GitHub, when the test
  plugs in a provider with `Simulator::oidc_provider`. The token's claims (`OidcClaims`: `repository_id`,
  `repository_owner_id`, `ref`, `event_name`, `sha`, `job_workflow_ref`, run id and attempt) come from the run;
  `Simulator::repository_ids` sets the ids. The grant stops working when the job ends (`OidcProvider::revoke`), failed
  or not. `permissions` are parsed strictly: an unknown scope, or a level GitHub rejects (`id-token: read`), is an
  error, never a silent "no token".
- **Fork pull requests:** after `Simulator::fork_pull_requests(true)`, `pull_request` runs come from a fork, as GitHub
  runs them for a contributor without write access: `secrets.*` holds only `GITHUB_TOKEN` (which reads the Actions
  API as the job's `permissions` say; mockci doesn't lower write levels to read for a fork), and no job gets an OIDC
  token request, even with `id-token: write`. Pushes and other events are unchanged; as on GitHub, `pull_request_target` and `workflow_run`
  for a fork's pull request keep secrets and tokens, since they run the default branch's workflow
  (`tests/mockci_pull_request_target.rs`). Every job sees
  `GITHUB_REPOSITORY_ID` and `${{ github.repository_id }}` (and `github.repository_owner_id`), from
  `Simulator::repository_ids`, and `GITHUB_REPOSITORY` (`mockci/repo`), `GITHUB_REPOSITORY_OWNER` and
  `GITHUB_WORKFLOW_REF` (`mockci/repo/<workflow file>@<the run's ref>`), also as `github.repository_owner` and
  `github.workflow_ref`. Not modelled: `pull_request_review` and `pull_request_review_comment` from forks, and a private repository's "send secrets to
  workflows from fork pull requests" setting.
- **A reference pass store** (`crates/passstore`, package `cigen-passstore`, test-only): an HTTP server on a random
  localhost port speaking the protocol in DIRECTION.md (`POST /v1/lookup`, `POST /v1/record`). It's also the OIDC
  provider (`store.oidc()`), so it knows every token's claims and decides scopes from them, never from a request's body:
  a push to the default branch (`set_default_branch`; until it's set, nothing is trusted) or to a ref listed with
  `trust_ref` writes trusted passes, every other ref its own scope (`Scope::Ref`), and lookups read the caller's scope,
  then trusted. It refuses tokens for another audience or whose `ref` doesn't start with `refs/`, records from any event
  but `push`, `pull_request`, `merge_group`, `workflow_dispatch` and `schedule` (`RECORDING_EVENTS`), keys that aren't
  `cigen/<scheme>/<generation>/<job id>/<hash>`, and more than 256 keys. Grants and tokens are random 128-bit strings
  the store remembers (not signed JWTs), and end with their job. A client has 2 seconds to send its request and 16 KiB
  of headers. `set_mode` switches `/v1/` to `Down` (closes the connection unanswered), `Slow(duration)`, `Garbage` (a
  200 that isn't JSON), `WrongKey` (a lookup's 200 names a key nobody asked about), `Error` (a 500 whose body is a hit for every key asked about),
  `OverQuota` (records get 429), `NotRecorded` (records get `{"recorded": false}`) or `AcceptAll` (every record gets 201 unchecked, so only the client can refuse one); the token endpoint keeps working, except in `OidcDown` (it answers 500). `token_requests` and `record_requests` count what clients sent.
  A lookup without a token, as a fork's job sends, names its `repository_id` in the body: once `set_public` lists that
  repository, it gets the repository's trusted passes and nothing else; otherwise, and for any tokenless record, a 401.
  It knows CircleCI's V3 tokens too (`grant_circleci`, below), for the projects `add_circleci_project` names with their
  organization and repository: it refuses a token of another project, another organization, or whose checkout or
  config comes from another repository (a fork build). Their passes belong to the project (`Repository::Circleci` with
  its `project-id`, never a GitHub repository's), are trusted only when the checkout and the config both come from the
  default branch `set_circleci_default_branch` names, and have no `sha` (the token names no commit). Any CircleCI job
  may record, into its own scope, except one rerun with SSH (`ssh_rerun`).
  A malformed `Authorization` header is refused, never read as no token.
- **Repository variables:** `Simulator::var` sets a `vars.<name>`, read by expressions in `if:`, steps and a job's
  `runs-on`. A `runs-on` expression is evaluated with `github`, `vars` and an empty `inputs` before the job picks
  its runner (`fromJSON(vars.RUNNER || '"ubuntu-latest"')`); one that reads anything else stays as written.
- **Tools in the image:** `Simulator::provide_file` places a file in the workspace after every checkout, the way a
  prebuilt runner image would provide a tool. `Simulator::provide_command` puts a command first on every step's `PATH`
  (a fake `rustup` that records how it was called), the way a runner image provides its tools. `Simulator::runner_env`
  sets an environment variable for every step, the way a runner's own environment would. Steps get the host's
  `HOME`-based `CARGO_HOME` and `RUSTUP_HOME`, so a fake that keeps state there gets its own directory instead:
  `Simulator::scratch_dir` (the fake `rustup` in `tests/support/mod.rs` uses one for `RUSTUP_HOME`). The skip tests point
  `CIGEN_RELEASE_URL` at a fake release on disk (`tests/support/release.rs`), so the generated install step downloads
  cigen and checks its checksum as it would from GitHub. A release folder missing its archive or checksum (CI's
  `Swatinem/rust-cache` restores `target/` with files taken out) is rebuilt and replaced (`tests/release_support.rs`).
- **Environments:** a job's `environment` (a name, or `{ name, url, deployment }`) is evaluated as an expression when
  the job starts, and a name that comes to `''` names none, as on GitHub (cigen-dev/kache-env-probe runs 47546197557
  and 47546197708). `Simulator::environment_secret` gives an environment secrets that replace the repository's of the
  same name in that job only, and the job's report says which environment it ran in. `Simulator::environment_var`
  gives it variables that replace the repository's in that job's `vars`, in its steps and its `runs-on` (whose
  environment name is evaluated first); a job's `if:` still sees the repository's. A fork's pull request still gets
  no secrets at all. `Simulator::environment_branches` gives an environment deployment branches ("Selected
  branches": `*` stops at `/`, `**` doesn't). A job whose run's ref matches none fails before its first step, its
  report's `error` says `Branch "<branch>" is not allowed to deploy to <environment> due to environment protection
rules.`, and the environment's secrets never reach it. That's `deployment: false` or not, and a pull request's
  `refs/pull/<n>/merge` is refused too (cigen-dev/env-branch-probe runs 47611909815, 47611909543 and 47612106422).
  `pull_request_target` runs on the default branch's ref, so that branch's rule lets it in. mockci doesn't model
  tag rules, required reviewers, wait timers, or the deployments GitHub creates without `deployment: false`.
  `tests/mockci_environments.rs`.
- **A record:** every run, job, step (with its log), cache lookup and save, and artifact goes into SQLite. Set
  `MOCKCI_KEEP=1` to keep the state directory (it prints the path) and open `mockci.sqlite` with `sqlite3`.
- **Cleanup:** the state directory (`mockci-*` in the temp directory, with each job's workspace and a copy of cigen,
  hundreds of MB for a skip test) is deleted when the simulator drops. A test process that's killed (an interrupted
  `cargo test`, a timeout) never drops it, so the directory holds an `owner` file with its process id, and each new
  simulator deletes the directories whose owner isn't running (`crates/mockci/src/state.rs`). A kept directory has no
  owner file, so nothing deletes it. Tests that need a path in the host's own `/tmp` make it with
  `tempfile::Builder::tempdir_in("/tmp")`, so a failing test still deletes it.
- **Job temp directories:** a job's `RUNNER_TEMP` (GitHub), and its `/tmp` and step scripts (CircleCI), are deleted
  when the job ends, however it ends, as a runner empties `RUNNER_TEMP` and a CircleCI container takes its `/tmp` with
  it. Every job that installs cigen unpacks a release there (about 190 MB for a debug build), so keeping them until the
  simulator dropped took a skip test past 8 GB of `/tmp`. `MOCKCI_KEEP=1` keeps them too.

- **GitHub's own matrix** (`strategy.matrix`, `crates/mockci/src/matrix.rs` and `attempt/matrix_job.rs`): each entry
  runs as a job of its own, named as GitHub names it (`tests (a)`, `tests (linux, 20)`; `JobReport::entries`,
  `JobReport::entry`), with its values in the `matrix` context of its steps, `env`, `outputs` and `runs-on`. The
  entries come from the axes, less what `exclude` matches, then each `include` added to every entry whose original
  values it matches, or appended on its own, as GitHub documents; or from an expression, such as
  `${{ fromJson(needs.gen.outputs.matrix) }}`. What follows was checked in the private probe repository
  cigen-dev/matrix-skip-probe:
  - The job's `if` is decided before its `strategy`, so a job that skips never has its matrix read, even when
    `fromJson` of a skipped job's empty output would fail
    ([run](https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47848620621)).
  - A matrix that can't be evaluated, or has no entries, gets the job no entries: dependents see `failure`, and the
    run fails ([run](https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47848620773),
    [run](https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47849113038)). The report's `error` says
    "strategy could not be evaluated", in mockci's own words: GitHub's message isn't in its API.
  - Under `fail-fast` (the default), a failed entry cancels the others still running
    ([run](https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47849113096)). mockci runs entries one at a time
    in order, so those before the failure finish and those after it are cancelled without starting; `max-parallel`
    changes nothing.
  - The job's result is `failure` when an entry failed, `cancelled` when the run was, otherwise `success`. Its outputs
    are the entries', merged. On GitHub, which entry's value wins depends on timing (in the run above, a cancelled
    entry's value won over a later one), so mockci takes the later entry in run order and a test mustn't depend on it.
    An empty value doesn't overwrite another entry's
    ([run](https://github.com/cigen-dev/matrix-skip-probe/actions/runs/47868417683)).
  - In that run, the `strategy` context holds `job-index`, `job-total`, `fail-fast` and `max-parallel`.
    `max-parallel` is the number written, or every entry when it isn't set. A job without a matrix sees
    `0`/`1`/`true`/`1`. Entry names show a number whole (`20`) and an object by its values (`{ x: 1 }` as `1`; only a
    one-key object was probed). mockci follows all of this.
  - In that run, an entry that failed under `continue-on-error` cancelled nothing, and its dependents saw the job as
    `success`. mockci gives the same result for `continue-on-error: true`: each failing entry succeeds, as a single job
    with it does. The expression form is refused (Strictness).

## Strictness

mockci fails instead of guessing, so a test can't pass because something was silently ignored:

- unknown keys at the workflow, job or step level (it would have caught `environment:` emitted as `env:` the other way
  round);
- a `runs-on` that looks like a container image (`ubuntu:latest`);
- `needs` naming a job that doesn't exist, or a cycle;
- an `if:` with text outside `${{ }}`, which GitHub treats as an always-true string;
- a status function (`cancelled()`, `success()`, …) in a `${{ }}` outside `if:` (a step's `run`, `with`, `env` or
  name, a job's `env` or `outputs`), for which GitHub rejects the whole workflow file, even in a step that never runs;
- unknown inputs to the actions it simulates;
- any other action, unless the test stubs it with `Simulator::stub_action` (which succeeds with the outputs given) or
  `Simulator::stub_failing_action` (which fails after exporting the variables given, as an action whose setup breaks
  halfway does; `tests/planner_scenarios.rs` stubs `actions/cache/restore` failing, as a cache service that's down
  fails every lookup). A stub logs each input it got, after `${{ }}`, as `with.<name>: <value>`;
- a local action (`uses: ./path` from the workspace, `uses: $/path` from a clone of the repository at the run's
  commit) other than a composite one whose steps are `run` steps with `shell:` (and `name`, `env`) or other local
  actions: inputs, `if:` and expressions other than `${{ github.action_path }}` are refused
  (`crates/mockci/src/local_action.rs`);
- a `strategy` key other than `matrix`, `fail-fast` and `max-parallel`, and "re-run failed jobs" when a matrix job
  failed (GitHub re-runs only its failed entries);
- in a matrix, an `exclude` key that isn't an axis, or more than 256 entries, both of which GitHub fails;
- a job's `if` that reads a context other than `github`, `needs`, `vars` and `inputs` (`matrix`, `strategy`, `env`),
  which GitHub's contexts table doesn't allow there;
- an expression in a job's `continue-on-error`, such as the docs' `${{ matrix.experimental }}` that lets some entries
  of a matrix fail: mockci takes only `true` or `false` there;
- `paths` trigger filters, a negated pattern in `branches-ignore` and glob cache paths, which it doesn't model yet.

## CircleCI mode

`Simulator::run_circleci(&event)` (or `run_circleci_with(&event, parameters)` for pipeline parameters) runs
`.circleci/config.yml` at the event's commit and returns a `PipelineReport`: the setup workflow, the workflows that ran
and the parameters they saw. It shares the simulator's repository, clock, record and project environment (`secret` and
`runner_env` become project environment variables). The code is in `src/circleci/`.

A pipeline starts from a push, a pull request, a merge group or a schedule (`Event::OnBranch` named `schedule`; any
other `OnBranch` is a GitHub trigger and refused). `Simulator::circleci_integration` sets how the project connects to
its repository, which decides the trigger values it defines: the GitHub App (the default) defines
`pipeline.trigger.type` and `pipeline.event.name`, GitHub OAuth those and `pipeline.schedule.name`, Server only
`pipeline.schedule.name`, and GitLab none of them. A schedule gives `schedule`, `schedule` and `mockci schedule` (another name with
`Simulator::circleci_schedule_name`); anything else gives
`github_app` (`github_oauth` on OAuth), `push` (`pull_request` for a pull request on the GitHub App) and an empty
name; cigen relies only on `schedule`. A config, setup or continued, that
names a `<< pipeline.* >>` value its pipeline doesn't define anywhere is refused before any job runs ("Unknown
variable(s): …"), as CircleCI's compile step is believed to do; CircleCI's docs also describe undefined values as
empty, and the throwaway-project check (sc-8527) settles which.

- **Setup workflows and dynamic config:** a `setup: true` config runs its one workflow with `CIRCLE_CONTINUATION_KEY`
  set. mockci runs `continuation/continue` and `continuation/finish` natively, since the orb's own script posts to
  CircleCI's API and writes to `/tmp` on the host. It models what the orb (version 1.0.0) checks: the continuation key,
  `parameters` as JSON or as a path to a JSON file. It also models what the continue API refuses: a second
  continuation, a setup config, and parameters the continued config doesn't declare or that have the wrong type. The
  continued config then runs with those parameters, and a workflow whose `when` is false is left out. A workflow's
  `when` takes CircleCI's logic statements (`and`, `or`, `not`, `equal`, and `matches`, a whole-value regex), with
  CircleCI's truthiness (`circleci/logic.rs`).
- **Jobs and steps:** workflow `requires` order, with statuses (`build: failed`, `build: [success, failed]`,
  `build: terminal`; plain `build` means `success`). A job whose requirements aren't met is blocked, reported as
  skipped, and counts as `not_run` for the jobs that require it. A required job the branch filters leave out is ignored,
  as on CircleCI, unless they leave out every job it requires: then it doesn't run either, and neither do the jobs that
  lose all their requirements that way. Branch `only` and `ignore` filters take exact names. An approval
  (`type: approval`) is approved as the workflow reaches it, unless a test holds it (`hold_approval`, #841): a held
  approval and every job behind it stay unrun, whatever statuses their `requires` name, and a job behind one that ran
  anyway fails the run. Steps: `checkout`, `run`
  (`/bin/bash -eo pipefail` by default, a `BASH_ENV` file every step sources, `environment`, `working_directory`),
  `persist_to_workspace` and `attach_workspace` (a job attaches the layers of every job upstream of it, in the order
  they ran), step
  `when` (`on_success`, `always`, `on_fail`), `circleci step halt` and `circleci-agent step halt` (the job stops after that step and succeeds: no later step runs,
  `when: always` included, #1116),
  `circleci run oidc get --v3` with `--claims '{"aud": "…"}'` or `--aud` (a V3 token from the `Simulator::oidc_provider`
  for the job's `CircleciOidcClaims`: the organization and project from `Simulator::circleci_ids`, and
  `refs/heads/<branch>` as both the checkout and the config ref; without a chosen audience, the organization's id; it
  refuses other claims, `--v1`, `--v2`, `--root-issuer`, and both flags together; the token ends with the job, where
  CircleCI's lasts an hour; the claims come from the simulator, never the job's environment; `ssh-rerun` is always
  false; not `$CIRCLE_OIDC_TOKEN*`), fork builds (`Simulator::fork_pull_requests`: a pull request's jobs get
  `CIRCLE_PR_USERNAME` and `CIRCLE_PR_REPONAME`, no project variables from `secret`, and no token, as when a project
  doesn't pass secrets to forks),
  commands with parameters, and `when` and `unless` steps with a boolean condition. `<< pipeline.parameters.x >>`,
  `<< pipeline.git.branch >>`, `<< pipeline.git.revision >>` and a command's `<< parameters.x >>` are substituted, with
  or without spaces; a name with no value is an error. `\<<` is CircleCI's escape: it stays a literal `<<`, without
  the backslash. Under `environment:`, an empty pipeline value becomes `<nil>`, as CircleCI's pipeline values reference
  says. mockci applies that under any key named `environment` and to a tag inside a longer value; CircleCI's docs show
  only a whole value in a job's `environment`, so both are on the throwaway-project checklist (sc-8527). `pipeline.id`
  is new for each pipeline, and the same in its continued config.
- **Each job gets its own home directory and its own `/tmp`**, and the working directory defaults to `~/project` inside
  the home. Steps reach the job's `/tmp` through `MOCKCI_TMP` (and `TMPDIR`); cache paths, `checksum` files and step
  directories under `/tmp/` resolve to it, so a cache saved from `/tmp/x` restores to the next job's `/tmp/x`, as on
  CircleCI. A job sees `CIRCLE_SHA1`, `CIRCLE_BRANCH`, `CIRCLE_JOB`, `CIRCLE_REPOSITORY_URL` (a `file://` URL for the
  repository), and for a pull request `CIRCLE_PR_NUMBER` and `CIRCLE_PULL_REQUEST`. A pull request builds its head
  branch, so give the event the head commit.
- **`parallelism: N`** (`src/circleci/containers.rs`) runs the job's steps in N containers, one after another, each
  with its own home, `/tmp`, `CIRCLE_NODE_INDEX` (0 to N-1) and `CIRCLE_NODE_TOTAL`; every job gets `0` and `1`
  without it. The job fails if any container does. Its report lists every container's steps, each name ending in
  ` (node <index>)`. All containers write to the job's one workspace layer.
- **The cache** (`src/circleci/cache.rs`), as `restore_cache` and `save_cache` see it: one scope for the whole project
  (every branch shares it); each key in order matches as a prefix, newest save first; caches are immutable and expire 15
  days after they're saved; files restore to the paths they were saved from. A save that fails partway (it meets a FIFO,
  socket or device, which mockci refuses to copy) fails its step and stores nothing, so no key points at half a cache. Keys support `{{ checksum "file" }}`
  (base64 of the file's SHA-256), `{{ .Branch }}`, `{{ .Revision }}`, `{{ .Environment.NAME }}`, `{{ epoch }}` and `{{ arch }}`
  (the host's OS and CPU, the same for every job).
  `.Environment` sees only CircleCI's own variables and the project's: a job's or an image's `environment:`, or an
  unset name, renders as `<no value>` on CircleCI and makes a constant key, so mockci refuses it.
- **Workspaces** (`src/circleci/workspace.rs`): `persist_to_workspace` adds a layer of the job's files (`paths`
  relative to `root`, without `..`, empty parts such as `//`, or globs), and `attach_workspace` copies into `at` the
  layers of every job upstream of the attaching job in its workflow (the jobs it requires, and theirs), oldest first. A
  job that failed before persisting left no layer, so a job that requires it with `terminal` sees only the others'.
  When two layers hold the same file and neither job is upstream of the other, they could have run at the same time,
  and attaching fails with CircleCI's "Concurrent upstream jobs persisted the same file(s)" error.

Steps run on the host, so every path a config names (cache paths, `checksum` files, `checkout` and step directories,
`working_directory`, the continuation's `configuration_path` and parameters file) resolves through one function
(`src/circleci/paths.rs`), which refuses `..`, `//` and any absolute path outside `/tmp`, and checks that the result
stays inside the job, following any symlink a step made. Caches keep symlinks as symlinks, as tar does, and a restore
replaces a symlink at its path and never writes through one to outside the job; workspace layers do the same. A
persisted path can't go through a symlink to outside the job, though its last part may be a symlink, which is kept as
one (unless the path ends in `/`). A job's `working_directory` must start with `~`. A step that writes to a literal
`/tmp` path reaches the host's: config meant to run in mockci writes to `${MOCKCI_TMP:-/tmp}`, as everything cigen
generates does. mockci sets `MOCKCI_TMP` to the job's `/tmp` (as `TMPDIR` is, until a step moves it), and CircleCI never
sets it, so there the step writes to the literal `/tmp` a `checksum`, cache or workspace path reads, even when a job
sets `TMPDIR` elsewhere (a macOS executor does, #422). Saving a `/tmp` path that's missing from the job's `/tmp` but
changed on the host since the job started (anything under it, allowing 2 seconds for filesystems that stamp files with a
coarse clock) is an error that says so. It also fails on unknown keys, orbs other than `continuation`, executors other
than `docker`, job parameters, glob cache paths, regular expressions in branch filters, logic statements in a step's
`when`, a `circleci` subcommand other than `step halt` and `run oidc get`, a `circleci-agent` subcommand other than
`step halt`, and a cache key template it can't render. The
`docker` image is checked but not used.

`tests/mockci_circleci.rs` and `tests/mockci_circleci_setup.rs` run hand-written configs through all of this, and
`tests/circleci_skip_scenarios.rs` runs the config the CircleCI provider generates; its fork scenario predates mockci's
fork builds, and sets `CIRCLE_PR_USERNAME` and `CIRCLE_PR_REPONAME` as project variables. `tests/mockci_circleci_oidc.rs`
runs the OIDC command and fork builds against the reference store.

## Writing a scenario

`tests/skip_scenarios.rs` shows the pattern: build a throwaway repository with `tests/support/fixture_repo.rs`, run
`cigen generate` in it, commit, then run the workflow in a `Simulator` and assert on the `RunReport`. Change files,
commit, advance the clock with `advance_days`, and run again: the cache and the record carry over between runs.

Tests that assert a planned skip need a case-sensitive temp directory. Steps see `GITHUB_ACTIONS=true`, so the planner
checks its workspace as on a runner, and where the filesystem folds case (macOS's default, a casefold directory on
Linux) it plans every job to run by design (`src/commands/plan_github/linux_only.rs`). Those tests start with
`if support::case_folding::planned_skips_refused() { return; }`, so on a Mac they print why and pass without checking
the skip. Run them on Linux or with `scripts/on-dev`. `a_planner_in_a_workspace_that_folds_case_runs_every_job` in
`tests/planner_runner.rs` checks the guard itself there.

```rust
let mut sim = Simulator::new(repo.path())?;
sim.runner_env("CIGEN_RELEASE_URL", &support::release::release_url());
let run = sim.run(".github/workflows/ci.yml", &Event::Push { branch: "main".into(), sha })?;
assert!(run.job("test").ran("Run tests"), "{run}");
```

`cigens_own_workflows_are_well_formed` runs the strict parser over cigen's own `.github/workflows/`.
`tests/mockci_reruns.rs` and `tests/mockci_checks.rs` show re-runs, `lookup-only` and the checks report.
`tests/planner_scenarios.rs` runs the generated planner (`skip: planner`) and its gate, and
`tests/planner_cancel_scenarios.rs` cancels it, its jobs and their passes (cache and store) part way.
`tests/pass_store_scenarios.rs` points a workflow at the reference store, and `crates/passstore/tests/` tests the store
over HTTP (`protocol.rs` scopes, `tokens.rs` grants and tokens, `failures.rs` modes and request limits).
`tests/pass_store_planner_scenarios.rs` and `tests/pass_store_gate_scenarios.rs` run the workflow cigen generates with
`pass_store:` against it (`tests/support/pass_store.rs`: the store, the planner fixture and a simulator wired together).

Printing a `RunReport` shows every step's result and log, and every cache event, so put it in assertion messages.

When you touch hashing, cache keys or skip conditions, add a scenario that changes an input and asserts the job runs.
Check that a new scenario can fail: break the code it protects and watch it go red. With the constant skip-cache key
put back, four of the scenarios fail.

## Not modelled yet

A step saving to the cache other than through `actions/cache` (so mockci can't show the cache poisoning STATUS known
problem 37 describes); `refs/pull/*` refs and `actions/checkout`'s `repository` input; `head.repo.full_name` and
`merge_commit_sha` in a `pull_request_target` payload; the read-only `GITHUB_TOKEN` of fork pull requests, matrix entries running at the same time, `paths` filters, "re-run failed jobs" after a cancel or a time-out, expressions in a job's `name`, a `runs-on` list
(`[self-hosted, windows]` is an error), cache size limits, concurrency groups (mockci runs one run at a time; a `cancel-in-progress` is `cancel_during` on
the run it cancels), reusable workflows, and
running service containers. On CircleCI: pipeline values in a command parameter's `default` (mockci leaves them as written), artifacts, who may use a context (a workflow entry's `context` gives the job the variables `Simulator::circleci_context` sets, and a context it doesn't have is an error), approval jobs, scheduled pipelines, a project that passes secrets to fork builds,
the 6-hour limit on continuing, and the continue API's "Conflicting pipeline parameters" refusal
(a parameter both configs declare, passed by the continuation, whose trigger value differs from the setup config's
default). Jobs and workflows run one at a time, alphabetically among those ready, so jobs that would run at the same
time on CircleCI see each other's caches; a scenario must not rely on that. A conformance job that runs the same scenarios on GitHub Actions and Blacksmith, to keep
mockci honest, is planned in [DIRECTION.md](DIRECTION.md).

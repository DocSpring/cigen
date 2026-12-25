# Direction

Decided December 2026. This is where cigen is going. What exists today is in [STATUS.md](STATUS.md); when the two
disagree, STATUS.md describes the code and this file describes the goal.

## What cigen is

Changed 7 December 2026: cigen is **the fast-CI compiler that does the best practices for you**. Skipping work that
already passed is one part of it, and not the headline: hash-based job skipping is basic, and many projects already
have a version of it. cigen's value is everything a project would otherwise have to learn, write and maintain one
optimisation at a time.

1. **Less config for complex CI.** You write a small config in `.cigen/`, with modules for toolchains and tools.
   `cigen generate` writes native provider config (`.github/workflows/*.yml`, `.circleci/config.yml`), committed,
   readable, deterministic and checked for drift. The test that it works: it generates the CI of real, complex
   projects (DocSpring's own CircleCI pipeline first, then large public projects) with much less config than they keep
   by hand, and nothing they need is lost.
2. **Fast by default.** Every generated job gets the speed optimisations a careful team would add one by one, without
   anyone thinking about them:
   - efficient checkouts: the smallest fetch the job needs (depth, blobless or treeless partial clones, sparse
     checkout where the job's inputs allow it), and no credentials left behind;
   - on self-hosted runners, a persistent local clone or mirror that a job fetches only the missing commits into,
     instead of a full checkout every time, set up by a module, with a guide for the runner side;
   - dependency and toolchain caches keyed correctly, from the modules;
   - and job skipping: a job whose inputs already passed doesn't run, decided once by a planner, never falsely
     (a missed input must never turn a failure into a green check).
3. **A best-practices linter for CI.** `cigen analyze` inspects a repository and its existing CI (whether or not it
   uses cigen) and reports which optimisations it has and which it's missing: the ones cigen does out of the box, and
   others it can only recommend. It's written for a coding agent first: an agent runs it, reads every suggestion with
   the exact change to make, and applies them itself (text for people, `--format json` for agents). A project can run
   it on a schedule if it wants new suggestions as the rules grow: an optional tip in the analyze docs, not a job cigen
   generates for everyone. It's like a linter whose findings are missing best practices, not missing keys or formatting.
   The detection heuristics and the suggestions are data in this repository, one rule per file, so the community can
   add and fix them with pull requests.
4. **Built for agents.** Locally, agents get answers in a second without pushing: `cigen plan`, `cigen explain <job>`,
   `cigen expand <job>`, and `cigen analyze`, whose suggestions an agent applies itself.

Case studies and the homepage lead with these benefits together, never with job skipping alone (CLAUDE.md, "Docs and
website").

Coding agents now write nearly all CI config, and they keep hand-writing the same optimisations: "skip jobs whose
inputs already passed" alone appeared in 232 public pull requests in 215 repositories between September and December 2026. Each copy is a few hundred lines with silent bugs. cigen should be the shared, tested implementation of all of
them.

"Write once, run on any provider" is not the headline either. GitHub Actions YAML runs on Blacksmith, Depot, Namespace,
Forgejo and (in preview) CircleCI. Multiple providers remain a useful escape hatch, and CircleCI matters because
DocSpring runs on it.

## Principles

1. **Inputs you can't forget.** A job declares its source files. cigen adds the rest itself: toolchain pins
   (`rust-toolchain.toml`, `.ruby-version`, `.tool-versions`, `packageManager`), lockfiles, image digests, and the job's
   own definition plus every script it calls (job fingerprints).

   Declared inputs come first; derived inputs are a convenience on top. Decided 11 December 2026:
   - cigen doesn't have to derive everything. A real project declares its inputs as groups, and most projects have a few
     `trust_inputs` entries for steps cigen can't read. That's normal use, not a failure.
   - DocSpring's own generator skipped jobs well for years with hand-declared input groups and nothing derived.
   - Derived-input work is driven by real projects' CI configs (the corpus, DocSpring, large public projects). The forms
     those configs use are what cigen reads; invented edge cases aren't worth extra review rounds.
   - When cigen can't read a step, it says so and points at `inputs` or `trust_inputs`. It doesn't try to model every
     shell, git or downloader spelling.

2. **Skipped jobs never start.** One planner job computes every hash with one batch lookup. Jobs that already passed get
   no runner. A final aggregator job counts "skipped" as passed for required checks. On CircleCI the plan becomes a
   setup workflow with a continuation.
3. **Never skip on doubt.** If the pass-record store is unreachable or returns garbage, everything runs. Skipping is an
   optimisation and must never fail or block a build.
4. **Trustworthy pass records.** Fork pull requests can't write them. A forced rerun never needs caches deleted by hand.
5. **Readable, deterministic output.** Generated files are committed and reproducible. Provider features
   cigen doesn't model stay available as escape hatches and are passed through untouched, never dropped.
6. **Fail fast with a fix.** Unknown keys are errors with a suggestion. Errors are available as JSON and say what to do
   next. No silent defaults.
7. **Built for agents.** Docs as plain Markdown with `.md` copies and `llms.txt`, an `install.md` an agent can be pointed
   at, skills shipped with the CLI, a strict published JSON schema, and `cigen adopt` to propose a config from existing
   workflows.

## The planner and pass-record stores

Designed December 2026. The GitHub planner is built behind `skip: planner` (PR #90; STATUS, "What works"), and
cigen's own CI runs on it; the pass-record stores aren't built. Without the planner, each job checks its own marker
after it starts. The planner replaces that with a plan made once, before any job starts.

A job that runs GitHub's own matrix (`github: { strategy }`) runs once per entry with one definition, so its pass
records must be per entry (STATUS known problem 23). The plan has one output per job, so until the planner can
enumerate a literal matrix it plans such a job as `run`, and each entry checks its own marker, keyed by
`cigen hash --matrix`. A matrix built by an expression (`fromJSON(...)`) can't be enumerated before the job starts and
always takes that path.

### The planned workflow

Every generated GitHub workflow with skippable jobs gets two extra jobs, `cigen_plan` first and `cigen_gate` last:

```yaml
cigen_plan:
  runs-on: ubuntu-latest
  outputs: # one pair per job, declared statically by cigen generate
    test: ${{ steps.plan.outputs.test }} # "run" or "skip"
    test_hash: ${{ steps.plan.outputs.test_hash }}
  steps:
    - uses: actions/checkout@v4 # the file-changing checkout options every planned job shares
    - name: Install cigen 0.3.0 # the install step (cigen_install)
    - id: plan
      run: cigen plan --github-output
test:
  needs: [cigen_plan, build]
  if: ${{ !cancelled() && needs.cigen_plan.outputs.test != 'skip'
    && (needs.build.result == 'success' || needs.cigen_plan.outputs.build == 'skip') }}
  steps:
    - checkout, install cigen
    - run: cigen hash --job test --expect ${{ needs.cigen_plan.outputs.test_hash }} --github-output
    - the job's own steps
    - output the hash it computed, for the gate to record
cigen_gate:
  needs: [build, test] # every job in the workflow, not cigen_plan
  if: ${{ always() }}
  runs-on: ubuntu-latest
  steps:
    # one clause per job: anything but success or skipped (failure, cancelled, empty, unknown) fails
    - if:
        ${{ !(needs.build.result == 'success' || needs.build.result == 'skipped')
        || !(needs.test.result == 'success' || needs.test.result == 'skipped') }}
      run: exit 1
```

- `cigen plan` hashes every planned job, looks the hashes up in the store in one batch, applies the rules below, and
  writes all its outputs at once at the end. A skipped job gets no runner.
  `cigen plan --hash-dir` has no `--matrix` yet: before the GitHub planner uses it, a job that runs GitHub's own
  matrix needs one hash per entry, as `cigen hash --matrix` gives it.
- **Fail-open by construction.** A job runs unless the planner's output for it is exactly `skip`. A planner that
  crashes, times out or never starts leaves the output empty, so everything runs. `!cancelled()` stops GitHub's rule
  that a job is skipped when a job it needs failed: this way a failed planner doesn't skip the whole workflow. The
  explicit `needs` checks then put that rule back for the job's other needs. A dependency the planner skipped counts
  as passed; one the user's own `if:` skipped still skips the job, as GitHub would.
- A job's own `if:` is ANDed onto the generated condition, never replaced.
- The planner costs one small runner on the critical path: checkout, install and hashing, about 20-40 seconds before
  any job starts. A workflow where nearly everything runs on every push can turn planning off (`skip: false`).
- Locally, `cigen plan` prints the same plan with a reason per job ("inputs changed: src/lib.rs", "passed in run
  1234 on main", "a job that needs it runs"). It reads any store reachable from a laptop; the GitHub Actions cache
  isn't, so with that store it shows hashes only.

### Required checks are never "skipped"

GitHub reports a job skipped by its `if:` as passing a required check. That still breaks in three ways:

- a workflow that never starts leaves its required checks pending for good;
- a GitHub matrix job skipped before expansion reports one check under the unexpanded name, so per-leg required checks
  stay pending (cigen expands matrices itself, so it avoids this one);
- other tools that read check runs (merge bots, dashboards, VisualCI's own aggregator) see "skipped" and may count it
  as missing or neutral. (DocSpring's VisualCI CI asks that required checks never show as skipped.)

Three ways to report success for a job that passed earlier:

- **The job starts and exits early (today's flow).** Each skipped job costs a runner: queue wait (minutes when
  runners are backed up), checkout and install, and a full billed minute on GitHub-hosted runners. That's most of what
  planning is meant to save.
- **One gate job, the only required check.** It costs nothing per skipped job: one job of about 5 seconds per workflow,
  with no checkout or install. Existing branch protection has to switch to requiring the gate alone, and skipped jobs
  still show grey in the run view.
- **The planner posts a commit status named after each skipped job.** It costs nothing either, but needs
  `statuses: write`, which fork pull requests don't get. A status isn't a check run, so a required check pinned to the
  GitHub Actions app won't accept it, and the job's own "skipped" check run still appears beside it.

**Decision: the gate.** `cigen_gate` is generated for every planned workflow. The docs and `cigen explain` tell users
to require `cigen_gate` and nothing else, and `cigen generate` prints that once when a workflow first gains a gate. The
gate passes only when every job's result is `success` or `skipped`. Failed, cancelled, empty or unknown results all
fail it, so it also stands in for "all checks green"; a mockci test pins that condition once it's built. Its name is
stable, so renaming or adding jobs never touches branch protection. A job that must be required on its own can opt out
of planning (`skip: in_job`) and keep today's early exit.

### The store trait

```rust
trait PassStore {
    /// The keys among `keys` that have a pass this run may trust. An error means "no passes".
    fn lookup(&self, run: &RunIdentity, keys: &[PassKey]) -> Result<BTreeMap<PassKey, PassRecord>>;
    /// Records a pass, in the scope of the run that earned it.
    fn record(&self, run: &RunIdentity, key: &PassKey, record: &PassRecord) -> Result<()>;
}
```

Backends, in order: the GitHub Actions cache (the default, no setup), the HTTP protocol below (VisualCI, or your own
server), then S3/R2 and Redis.

- **GitHub Actions cache.** The planner generates one `actions/cache/restore` step per job with `lookup-only: true` and
  `continue-on-error: true`. It reads their `cache-hit` outputs, so a cache-service error reads as a miss. The job
  records with `actions/cache/save`, using the same `path` (the cache's version hashes it). Batch lookup through the
  cache service's internal API is possible but undocumented, so it isn't the default.
- **S3/R2 and Redis.** One object or key per pass, with a lifecycle rule or TTL for expiry. S3/R2 is built
  (`pass_store: { s3 }`, `src/store/s3.rs`). A lifecycle rule expires a pass 30 days after it was written, not after
  its last hit, so an unchanged job runs again once a month. Possible follow-up: re-record a pass the trusted push hit,
  refreshing its age; the gate would then need `cigen_plan`'s outputs, so `cigen_plan` would need
  `continue-on-error` to keep the gate failing open.
- **A free hosted store on visualci.com**, speaking the protocol: sign in with GitHub, no secrets to set up. Unlike the
  GitHub cache, it has no 7-day eviction and supports batch lookup. Its account page shows recent records, usage and
  "why did this run?" history, with **Purge all** and purging by job or key prefix.

### The protocol (specifies VisualCI's pass-record API)

Key: `cigen/<scheme>/<generation>/<job id>/<hash>`, case-sensitive ASCII. `scheme` and `generation` are decimal numbers
that fit in 32 bits, with no leading zero; the job id is the job's generated name (ASCII letters, digits, `-` and `_`);
the hash is the 64-character lowercase hex SHA-256 `cigen hash` prints. A server refuses any other key with a 400.

- `scheme` changes only when the hashing changes, so a cigen upgrade that hashes the same way keeps old passes.
- `generation` comes from the config (`skip.generation`, default 0). Bumping it purges every pass.
- The job's hash covers its runner (`image`, `runs-on`), so the key needs no OS part.

**Baselines (#837).** A `changed_from_main:` baseline says "at this commit of the default branch, this job's hash was
this". It goes over the same two endpoints under a key of its own kind,
`cigen-baseline/<scheme>/<generation>/<job id>/<commit>/<hash>`, where the commit is 40 or 64 lowercase hex digits.
No key is both kinds, so a pass lookup never reads a baseline. A server that doesn't know the kind refuses it with a
400, and the client reads that as no baseline, so the job runs. A server that knows it:

- records one only from a push to the default branch itself: not a listed trusted ref, another event, or (on
  CircleCI) a job rerun with SSH or one whose checkout and config aren't both the default branch. Any other caller
  gets a 403, whatever the body says. A baseline goes to the trusted scope;
- reads baselines from the trusted scope only, never the caller's own, and answers none to a lookup without a token.

The conformance tool checks both (`crates/passstore-conformance/src/cases/baselines.rs`).

The store doesn't yet check that a baseline's commit is the commit the push was for. A push job on the default branch
could record a baseline under another commit, and a branch whose merge base is that commit would then skip against it.
Only a job that can already write trusted passes can do this, so it's no new privilege. On GitHub the OIDC token
carries `sha`, and #849 covers binding the key's commit to it. A CircleCI OIDC token (V3) names the project, pipeline
and branch, but no commit, so a CircleCI store can't make that check from the token alone. It would have to look the
pipeline's commit up in CircleCI's API, which needs credentials a store shouldn't hold.

Over HTTP, JSON both ways. The client is configured with a base URL and no host is hard-coded: paths are relative to
it (VisualCI will serve something like `https://api.visualci.com/cigen/`).

```text
Authorization: Bearer <OIDC or API token>                      (left out only by a tokenless fork lookup)
POST <base>/v1/lookup  {"keys": ["cigen/1/0/test/9f2c…", …]}   (at most 256 keys)
                       + "repository_id": <number>, only when there's no token (forks, below)
  → 200 {"passed": [{"key", "scope", "sha", "ref", "run_url", "recorded_at", "cigen_version"}]}
POST <base>/v1/record  {"key", "job", "sha", "ref", "run_url", "run_attempt", "cigen_version"}
  → 201 (or 200 if this scope already has the key; a record is never changed)
     {"recorded": true}, or {"recorded": false} when it wasn't kept (quotas, below); no body, or an object
     without `recorded`, means true; any other body is an error
```

Being listed in `passed` is the pass: there's no per-pass flag, and a key that has no pass is left out. Each key
appears at most once, and only keys the request asked about. `key`, `scope`, `sha` and `ref` are required strings;
`run_url`, `recorded_at` (when the store recorded it, as the store writes it) and `cigen_version` are optional, each a
string or a number (read as its text; the reference store's `recorded_at` is a counter). Lookup
passes don't name the job: the key does. `scope` is `"trusted"` or `"ref"`, so "why did this skip?" can say where the
pass came from. The client follows no redirects and sends a token only over HTTPS, or plain HTTP to `localhost`, `127.0.0.1` or `[::1]`
(then bypassing any proxy in the environment), and never to a URL with user info (`http://localhost@evil.com` is a
request to `evil.com`). A tokenless lookup reads trusted passes only: a `ref` pass in its answer is a miss. A real server takes a record's `sha` and `ref` from the token's claims, never from its body, which the run can
spoof: promotion on merge trusts the recorded `sha`.

**Auth and scope: the server decides, never the request.** On GitHub Actions the client sends a GitHub OIDC token
(audience `cigen`). Elsewhere it sends an API token. The server reads the token's claims, `repository_id`,
`repository_owner_id`, `ref` and `event_name`, and assigns a scope:

- **trusted:** a push to the default branch or to a ref the account lists as trusted (release branches);
- **ref:** every other ref, each in its own scope (`refs/pull/123/merge`).

Passes belong to a repository by `repository_id` alone, never its name, so a renamed or transferred repository keeps its
passes, and a new repository with an old one's name can't read them. `repository_owner_id` decides which account the
repository is under (quotas, trusted refs, billing): a transfer moves its passes to the new owner's account.

The token doesn't carry the default branch. The server learns it from its GitHub App installation, or from the public
repository API (public repositories only). A private repository without the App needs its trusted refs listed on the
account page; until then every run gets a ref scope, which never skips on `main` but is safe.

A lookup reads the run's own scope and then trusted. A record goes to the writer's own scope only. So a pull request
reads `main`'s passes, but `main` never reads a pull request's, and pull requests can't read each other's.

- Whenever there's a token, the repository comes from it, never from the body. One repository can't read or write
  another's passes. The one exception is the tokenless fork read below.
- A record holds hashes, job names and who wrote it (ref, commit, run link), never code.
- **Errors fail open.** A timeout (2 seconds per call, 10 for a whole lookup, no retries), a redirect, any non-2xx
  response, a body that breaks the rules above or one over 4 MiB counts as no passes, and the run still goes green.
- **Quotas.** The hosted store has per-owner quotas and rate limits. A record over quota comes back as a 429, or as a
  2xx with `"recorded": false`. The client treats both as "not recorded", and the job still succeeds.
- **Expiry and purging.** A pass expires 30 days after its last hit. The store keeps history ("why did this run?")
  separately from the live keys, and purges by account, job or key prefix.

### Keeping untrusted runs from writing trusted passes

A pull request can edit the workflow, and its code runs in the job. Any credential the job holds is therefore the
pull request's to use. Scoping has to be enforced by the store:

- **GitHub Actions cache:** GitHub enforces it. Caches written on a pull request's ref are visible only to that pull
  request, while the default branch's caches are visible to all. Forks get the same rule.
- **HTTP protocol (VisualCI):** OIDC claims, checked by the server as above. Fork pull requests get no OIDC token. For
  public repositories they may read trusted passes without a token: the lookup then carries a `repository_id`, used only
  when there's no token. The server checks that the repository is public and returns trusted passes only, which
  exposes job names and hashes (fine for public code). Private repositories' forks run everything.
- **S3/R2 and Redis:** static credentials can't tell one pull request from another. The credentials that write trusted
  passes live in a GitHub environment (`cigen-pass-write`) whose deployment branches are the trusted refs; the gate
  names it (`deployment: false`, which still applies the branch rules) only on a push to a trusted branch. Pull
  requests get read-only credentials and record nothing: they skip on what the trusted branch passed. Built for S3/R2.
- **Only triggers that run their own ref's code record:** `push`, `pull_request`, `merge_group`, `workflow_dispatch` and
  `schedule`. Every other trigger (`pull_request_target`, `workflow_run`, `issue_comment`, `check_run`,
  `deployment_status`, `repository_dispatch`, …) runs a workflow from a trusted branch on input it doesn't control,
  such as a pull request a `/test` comment checks out. Its ref is usually the default branch (always, for
  `pull_request_target`, since GitHub's change of 8 December 2025), so if it could record, its passes would land in a scope trusted runs read. Every store needs
  this, not only the HTTP one: under the GitHub Actions cache, an `issue_comment` run on `main` saves into the default
  branch's scope, which every pull request and push reads. So the generated save or record step runs only when
  `github.event_name` is one of the five; under any other trigger a job may skip but never records. The HTTP store also
  refuses such records itself (403), whatever the client does. Today's in-job flow checks it (STATUS known problem 27,
  resolved). Under the GitHub Actions cache that guard covers only cigen's own steps: if any workflow runs a pull
  request's code under one of those triggers, that code runs in the default branch's cache scope and can save a pass
  key there itself (cache poisoning), so the cache store can't be trusted in that repository; only the HTTP store,
  whose server checks the event, holds (STATUS known problem 37). `cigen generate` warns about the shape it can see in
  its own workflows.
- **Forced reruns.** "Re-run all jobs" reruns the planner with `github.run_attempt > 1`, and the planner then plans
  every job to run. "Re-run failed jobs" doesn't rerun the planner, which succeeded, so its outputs carry over, and only
  the failed jobs (which have no pass) run again. A `workflow_dispatch` input `cigen_force` plans every job to run.
  Nobody deletes caches by hand.
- **Promotion on merge (VisualCI, installed repositories only).** On the GitHub App's merged event, if the merge
  commit's tree equals the tree of the tested `refs/pull/N/merge` commit (the records' `sha`), the store copies those
  passes into trusted, so `main` doesn't rerun the tree it just tested. If the trees differ because `main` moved,
  nothing is promoted.

### Pass stores on CircleCI (known problem 28)

**Steps 1 and 2 of 3 built:** mockci's CircleCI OIDC and the reference store's CircleCI issuer
(`crates/mockci/src/circleci/cli.rs`, `crates/passstore`, `tests/mockci_circleci_oidc.rs`), and the HTTP store on
CircleCI (`plugins/provider-circleci/src/store.rs`, `tests/circleci_http_pass_store.rs`). Nothing here is checked against
real CircleCI (the same missing token as #277). The rest of this section is the design as agreed; where step 2 differs
from it, it says so.

On CircleCI the cache is the only store, and every branch shares it: a branch whose config saves under `main`'s key
isn't stopped (known problem 28). Contexts can't fix it, since a context restricted to one branch fails every other
branch's workflow.

**What makes a store possible.** CircleCI's V3 OIDC token (`circleci run oidc get --v3 --claims '{"aud": "cigen"}'`;
only `aud` can be chosen) has

`sub = org:<org>:project:<project-id>:user:<user>:checkout-source:<repo>:checkout-ref:<ref>:config-source:<repo>:config-ref:<ref>`

`config-ref` is where the pipeline's config came from. A branch that edits its config to write `main`'s passes still
gets its own ref in `checkout-ref` and `config-ref`, so a rule that requires both to be `refs/heads/main` can't be met
from it. CircleCI's own AWS example is that condition on `sub`. V2 tokens have only `vcs-ref`, which isn't enough. A
fork build gets no token unless the project passes secrets to forks. The token carries no commit and no event.
Source: CircleCI's [OpenID Connect tokens](https://circleci.com/docs/guides/permissions-authentication/openid-connect-tokens/)
and [custom claims](https://circleci.com/docs/guides/permissions-authentication/oidc-tokens-with-custom-claims/) pages,
read 6 December 2026.

**Lookup: the setup job.** `Hash jobs` is unchanged. In place of the per-job `restore_cache` lookups, `Plan jobs` runs
`cigen plan --circleci-continue … --store-url <url>` (or the S3 flags), one batched lookup. The HTTP store gets a V3
token with audience `cigen`; S3 reads the read-only key from project environment variables, as the GitHub planner does.
It fails open: no token, no key, a timeout, any non-2xx, a body that breaks the protocol or a refused key makes that job
(or every job) a miss, with a warning, and the plan goes on, under the same limits as on GitHub (2 s a call, 10 s a
lookup).

**Records: the gate.** A planned job that passed (after its fork and toolchain checks) writes its hash to
`/tmp/cigen/gate/<job>/pass/<workflow id>/<container>` and persists it beside its gate marker, but only when its own
token's `oidc.circleci.com/ssh-rerun` is exactly `false`: the gate records with its own token, which says nothing of
the job's, and CircleCI runs an SSH rerun as a workflow rerun. That stops an accidental record from an SSH rerun, not
a deliberate one: a person in an SSH rerun on the trusted branch can write
`gate/<job>/pass/$CIRCLE_WORKFLOW_ID/<node>` before `persist_to_workspace`, and the gate records it, as they could
write the marker before `save_cache` in cache mode. Closing it would take records signed with each job's own token. Built differently from the first design: every container
of a `parallelism` job writes its own, so the gate records the job only when all of them passed with the same hash, and
store mode needs no `cigen_record_<job>` recorder. The gate reads only its own workflow's files, since a rerun from
failed inherits the workspace of the workflow it reruns, and ignores a file that isn't 64 lowercase hex digits; each
`--job` is one quoted argument. `cigen_gate` installs cigen and runs `cigen record` for those jobs, then its check, as
on GitHub. A record always exits 0 with a warning; a failed job has no pass file and records nothing. Every job can get
a V3 token itself (`circleci run oidc get --v3 --aud cigen`), so a job's commands could record a pass directly: the
same exposure as cache mode's `save_cache`, bounded by the store's scoping (only `main`'s code under `main`'s config
writes trusted passes).

**Only `main` writes trusted passes.**

- **HTTP store (and `crates/passstore`):** the server serves a CircleCI project it was told about: its `project-id`,
  its organization and its repository (`github.com/<org>/<repo>`). It verifies the token against that organization's
  issuer (`https://oidc.circleci.com/org/<org-id>`; never the shared `--root-issuer`, and `org-id` must match) and
  scopes from its claims, never the body. It refuses a token whose `checkout-source` or `config-source` isn't the
  project's repository: CircleCI's docs say to check the repository claims, because a fork build gets a token when the
  project passes secrets to forks, and a fork's `main` would otherwise pass for the project's, and its branches would
  share the project's branches' scopes. The scope is trusted only when `checkout-ref` and `config-ref` are both a
  trusted ref (`refs/heads/main` by default); otherwise it's `ref:<checkout-ref>`. A lookup reads its own scope, then
  trusted. A token from a job rerun with SSH may look up but never record, since whoever reruns it can type anything
  into it: a token whose `ssh-rerun` is missing or anything but `false` counts as one, in the reference store too.
  (In store mode the gate records, with its own token: see "Records: the gate" for what that leaves open.) The protocol is unchanged: the store learns a second issuer. Passes from CircleCI have no `sha`
  (the token names no commit).
- **Any pipeline on the trusted branch records trusted passes, whatever started it** (a push, a schedule, the API or a
  manual run), unlike GitHub, where only a `push` does. On CircleCI the token can't tell them apart reliably (it names
  no event), and what runs is the trusted branch's code under its own config either way. A trigger chooses only
  pipeline parameters, and every `<< pipeline.* >>` value a job uses is in its hash, per value; a parameter a job
  doesn't use can't change what it does. Triggering through the API takes a token with write access to the project.
- **The client** treats every refusal as a miss: a 401 or 403 (a fork build, a ref CircleCI reports as `unknown`, an SSH
  rerun's record) costs a run, never a skip. Built.
- **A real store** (VisualCI's, verifying CircleCI's signed tokens) treats a missing or non-boolean
  `oidc.circleci.com/ssh-rerun` as a rerun, and matches the repository exactly, so it should take the project's
  repository (`checkout-source` as CircleCI spells it) from a real token when the project is set up, never from what
  someone types: a case mismatch would make every lookup a silent miss.
- **S3 on AWS:** the gate trades the V3 token for write credentials with STS `AssumeRoleWithWebIdentity` for
  `pass_store: { s3: { circleci_write_role: <arn> } }`. The docs give the trust policy (`StringLike` on `sub` with
  `checkout-ref:refs/heads/main` and `config-ref:refs/heads/main`, the repository named in full) and the role's policy
  (`s3:PutObject` under the prefix). On any other branch the exchange is refused and the gate records nothing. The
  IAM OIDC provider is the organization's issuer, which pins the organization. AWS matches only `sub` and `aud`, so the
  policy can't see `ssh-rerun`: with S3, someone who reruns a `main` job with SSH could write a trusted pass. The docs
  will say so, and that the HTTP store refuses it.
- **S3 elsewhere (R2, MinIO)** has no web-identity exchange, and a static write key would be readable by every branch,
  so on CircleCI cigen refuses `s3` without `circleci_write_role`, naming the AWS role or the HTTP store as the fix.
- **S3 keys** are under `<prefix><project-id>/`. The setup job reads the project id from the token's claims when it has
  one, and otherwise from a required `circleci: { project_id }` setting (`CIRCLE_PROJECT_USERNAME/REPONAME` would break
  on a rename).

**Tests (mockci's CircleCI mode).** `main` passes and records, the next `main` pipeline skips, and a branch skips on
`main`'s pass. A branch's record is never trusted on `main`: the branch records (HTTP: in its own scope; S3: STS
refuses, nothing is written), then `main` at the same commit runs every job, also with a config the branch edited to
name `main`. Fails open: a store that's down, slow, garbled, answers with the wrong key or 403, and no token: every job
runs and the gate is green. Without `pass_store`, generation and every hash are unchanged.

**Order.** 1. mockci's CircleCI OIDC, and the reference store learns the CircleCI issuer (built). 2. The HTTP store on
CircleCI: the planner's lookup, the gate's records, the tests above (built). 3. S3 with `circleci_write_role`: the STS exchange,
a fake STS in `crates/s3fake`, tests. Known problem 28 is resolved only for projects that use a store; the default
cache store keeps it, and its text says so.

### Merge queues

GitHub runs a merge group on a temporary branch, `refs/heads/gh-readonly-queue/<base>/pr-<n>-<sha>`, with event
`merge_group`, and moves the base branch to the commit it tested when the group passes. The default `on:` includes
`merge_group` (without it the queue's required checks never report), and the in-job skip flow works there unchanged:
it's safe, and every job still reports success under its own name. `tests/merge_queue.rs` pins what follows from
GitHub's cache scopes: a merge group reads its own branch and the default branch, so it skips on `main`'s passes, never
on the pull request's or another group's; its records go to a branch nobody reads afterwards. A job the pull request
changed therefore ran three times: on the pull request, in the queue, and on `main` (STATUS known problem 25, now
resolved for the planner).

- **Queue after the pull request.** The GitHub Actions cache can't fix this: GitHub enforces the scopes. A store that
  speaks the protocol can: the merge group's OIDC token has `event_name: merge_group` and its own ref, and VisualCI
  could let a merge group read the passes of the pull request it contains when the trees are equal (the same check as
  promotion on merge).
- **`main` after the queue.** Built for `skip: planner` (PR #482; docs/skipping.md, "`main` after the queue").
  Rather than trust a job's conclusion and name in the merge group's run (job-level `continue-on-error`, a passed step
  whose toolchains weren't checked, display-name collisions and matrix entries would each mislead), the merge group's
  gate hands on exactly what it recorded: `cigen-passes-<attempt>`, `<job> <hash>` lines. On a push to the default
  branch, the planner finds that run through the Actions API, checks every field itself (event, commit, workflow path,
  repository and head repository ids, completed `success`; the newest wins), downloads the file with the pinned
  `download-artifact`, and skips a job only on its exact planned hash. Every doubt fails open. The plan job gets
  `actions: read` in its own `permissions` block. Not built: the same for the in-job flow (one extra step before the
  cache restore), and for CircleCI, whose merge queues aren't a feature.
- `cigen_gate` lives in the same workflow, so it runs for merge groups too and stays the only required check.

### Why it can't skip falsely

- **One binary.** The planner and the jobs install the same pinned release, or take the same `cigen_install` artifact.
- **The same files, at the same commit.** `lfs` and `filter` go into the planner's checkout when every
  planned job sets the same literal values; when they don't, the jobs that set any always run. A job whose checkout the
  planner can't stand in for always runs, with that as the reason: another commit (`ref`), another tree (`repository`,
  `path`, `github-server-url`), files left out (`sparse-checkout`), submodules the hash doesn't read (`submodules`), history or tags the job may read (`fetch-depth: 0`,
  `fetch-tags: true`), leftover files (`clean: false`), or an option set from an expression. Options that don't change
  the files (`persist-credentials`, `token`, a positive `fetch-depth`) don't matter. Built.
- **Upstream changes reach downstream jobs.** A job's hash includes the hashes of the jobs it `needs`, so a changed
  build makes the tests that use its artifact run. Today's hash does this too (PR #30).
- **Skips are closed under `needs`.** A job is skipped only if every job that needs it is skipped too, because a
  skipped job leaves no outputs or artifacts behind. A job listed in another's `after:` (an order-only dependency
  that consumes nothing) is one exception: see "Order-only dependencies" below. A producer whose outputs are saved
  with its pass will be the other: see "Restoring a skipped producer's outputs".
- **The job checks the plan.** It recomputes its hash before its own steps and records under its own hash. A
  difference from the planner's hash is a warning annotation (a cigen bug), never a failure. mockci asserts it never
  happens.
- **Only full passes are recorded.** A job writes its record as its last step, only after every step before it
  succeeded. It never records when cancelled, and never under the triggers above.
- **Doubt runs.** Store down, a slow store, garbage, a planner error, or a plan whose output is missing all mean the job
  runs. A skip needs an exact key match on a record the run's scope may trust.

### Restoring a skipped producer's outputs

Skips are closed under `needs` because a skipped job leaves nothing behind: when a job that downloads another job's
output must run, the job that makes it runs too, only to rebuild it. Outreach replays show this is the largest cap on
skipping after Windows (in one Python project, 11.7% of job runs skip today and 28.9% would if a skipped producer's
outputs could be restored; two other large projects have the same shape). DocSpring's generator already restores
them, and cigen builds the same design on each provider's own cache, never a cache service of ours.

- **The config.** A producer names what its dependents use with `artifacts:` (paths, as globs are matched today). The
  key is accepted now and generates nothing; once this is built it means "saved with the pass, restored where a
  dependent runs". `retention` is refused while the outputs live in the pass's own record (below): they expire with it.
- **When the producer may skip while a dependent runs** (`after_checks::restored_needs`, sent as
  `JobDefinition.restores`; the planner's `--restores JOB=NEED`, which must also be a `--needs` edge). The dependent
  restores a need's outputs only when the need has `artifacts:` and is a `needs` edge (not `after`), and neither the
  dependent nor any job downstream of it takes anything else from the need or from a job upstream of the need that
  only the need keeps running: no `needs.<need>` read (outputs, `result`, in an `if:` too), no artifact download, no
  cache restore that could find a key they save, no CircleCI workspace attach to a persist. These are the `after`
  checks (`reasons`, `producers`), with the dependent's edge to the need read as order-only. Any of them keeps the
  need running whenever the dependent runs. The plan then skips the need only on its own hit, and only while every
  running job that needs it restores it; with no restored edges the plan is unchanged. The provider sends `--restores`
  only for a planned need it generates the restore for.
- **One record (the default).** The producer's pass and its outputs are one store entry. On GitHub that's one
  `actions/cache` entry holding a tar of the outputs, saved by the producer itself after every other step succeeded
  (the gate doesn't have its files); the entry's existence is the pass. The planner's lookup stays lookup-only (nothing is downloaded), so a hit means the outputs are there
  too, and an evicted entry takes both: the producer runs again on its own. GitHub evicts per entry (least recently
  used past the repository's limit, or unused for 7 days), which is why the outputs can't sit in an entry of their
  own beside the pass: two entries of the same age can be evicted apart.
- **A rerun refreshes both.** Cache keys are immutable, so the key gains a suffix per save (the run's id and attempt,
  as DocSpring's `{{ epoch }}` does), and the lookup matches the newest entry for the hash by prefix. A rerun saves a
  fresh copy with a fresh pass, so neither ages past the other. The planner hands each running dependent the exact
  key it matched (`cache-matched-key`), so the dependent restores that entry whatever runner it's on, rather than
  building a key from its own `runner.os`.
- **The outputs travel with the run when the producer runs** (built in sc-9471 B2, after mockci showed a dependent
  on its own runner had nothing on the first run). Before it passes, the producer checks its outputs, packs the tar
  and uploads it as the run artifact `cigen-outputs-<job>`, on every trigger, so a run that may not write the cache
  still hands them on. A dependent downloads it when the producer ran and restores the cache entry when the plan
  skipped it, after its checkout (whose clean would delete what it restored), then unpacks and checks.
- **The restore fails closed.** Where a dependent runs and its producer skipped, a step before the dependent's own
  restores the producer's entry and checks every output path exists. A miss fails the job with an error naming the
  producer, its hash, the missing output and the likely cause (evicted after the plan looked it up, or recorded
  without it), and the fix ("Re-run all jobs", or a manual run with `cigen_force`; on CircleCI a commit flag with
  `effect: rerun`): never a silent rebuild or an empty directory. The producer's record step checks its outputs exist
  before saving, so a pass is never recorded without them.
- **Two stores** (passes in an HTTP store or S3, outputs in the provider's cache): the pass must expire no later than
  its outputs, preferably a little earlier, and validate refuses a config whose output store keeps entries for less
  time than its pass store. Until that check exists, `artifacts:` with a pass store is a config error.
- **CircleCI** follows on the same rules, with one difference: the outputs go in an entry of their own,
  `cigen-outputs-v1-<job>-<hash checksum>-branch:<branch>:{{ epoch }}`, beside the pass marker. The setup job looks
  the markers up with `restore_cache`, and CircleCI has no lookup-only restore, so one entry would download every
  producer's outputs into the setup job. Two entries are safe there because CircleCI expires an entry a fixed time
  after it was saved ("When you save a cache, its retention countdown begins immediately", CircleCI's
  [persisting data](https://circleci.com/docs/guides/optimize/persist-data/) page, read 12 December 2026). That a
  restore never extends an entry's life is our inference from that sentence: the page doesn't say so outright. A
  dependent restores the outputs from its own branch, then from the default branch, as the setup job looks up markers:
  a pass on another branch never counts, and that branch's outputs could differ for the same hash. The
  producer saves its outputs only when it's about to record, and saves its marker last, so no pass is recorded
  without its outputs. A key ends with a separator before the epoch, so one hash's prefix never matches another's
  entry; `restore_cache` then takes "the most recent matching cache" ([caching](https://circleci.com/docs/guides/optimize/caching/)).
  When the producer ran, its dependents attach its outputs from the workspace. When it skipped, the setup job passes
  `--restores` and a dependent restores the entry after its checkout, checks every output and fails closed as on
  GitHub, its fix a rerun with `skip_cache: true` or a commit flag with `effect: rerun` (done, unreleased: known
  problem 17).
- **Replay** models it (done: `src/planning/restored.rs`), so a producer whose dependents only take its `artifacts:`
  can skip in the count.
- **Windows and macOS consumers (built, #861).** Before #861 only a Linux job restored, so a Windows job that
  needed a Linux build made the build run. A probe settled what blocks the others
  ([run](https://github.com/cigen-dev/restore-crossos-probe/actions/runs/48988951458)): the `~/.cache/cigen/outputs`
  entry a Linux producer saves restores on `windows-latest`, `windows-2022` and `macos-latest` with the same version
  (every image has zstd), once a Windows restore sets `enableCrossOsArchive: true`. `actions/cache` stores paths
  relative to the workspace, so on Windows the tar lands in `D:\.cache\cigen\outputs`
  (`$GITHUB_WORKSPACE/../../../.cache`), not the runner's home, and a `../` path in place of `~` is refused ("Relative
  pathing '.' and '..' is not allowed"). So the entry, its key, the producer and the planner stay as they are, and
  Linux consumers' steps don't change. A hosted Windows or macOS consumer outside a container may receive. A Windows
  one restores with `enableCrossOsArchive`, and its unpack reads the tar from that path, through `cygpath -u` (GNU
  tar reads `D:` as a remote host), as it must the run artifact's `$RUNNER_TEMP`. On macOS, whose `tar` is bsdtar
  without `--skip-old-files`, it unpacks with `gtar`. The producer must be on a GitHub-hosted Linux runner, whose
  workspace is three folders under its home: anywhere else the tar lands elsewhere. cigen sees both runners when it
  generates, so for such a pair the producer runs whenever the job does and `cigen generate` warns; the unpack still
  fails with "its cache entry is gone" as the backstop, never a silent rebuild.

Tests (as for every skip change): evict the producer's entry and assert the producer runs; store an entry without one
output and assert the dependent fails with the message; change an input and assert the producer runs.

### Order-only dependencies (`after`)

A job's `after: [jobs]` means it starts once they've succeeded (or passed before), and consumes nothing from them:
no outputs, artifacts, caches or workspace. It's generated exactly like `needs` (GitHub `needs:`, CircleCI
`requires:`). A job named in both `needs` and `after` is an error. Built for 0.2.2 (STATUS.md has the details):

- **Only the closure changes.** A planned job may skip while a job that has it in `after` runs; `needs` edges still
  force their jobs to run. The GitHub decide step and CircleCI's `cigen plan` get the order-only edges as
  `--after <dependent>=<job>`, the local plan and `cigen replay` read them from the config, and `cigen explain` and the
  plan's reasons name them ("`x` is in `y`'s `after`: `y` consumes nothing from it").
- **The hash still covers `after` jobs.** That's the net for consumption cigen can't see: when an `after` job's inputs
  change, it runs, the dependent's hash changes, and the dependent runs after it and gets the fresh output. The worst
  case is a dependent that runs while its `after` job was skipped and finds nothing, usually a red run, never a reused
  pass. Not planned: dropping `after` jobs from the hash, which would turn an undetected consumer into a false skip.
- **A failed `after` job stops the dependent.** GitHub's planned condition accepts a need that succeeded or that the
  plan skipped, never one GitHub skipped because something upstream failed, nor a failure or a cancel. On CircleCI the
  plan takes a skipped `after` job out of the dependent's `requires`.
- **Generation refuses a dependent it can see consuming an `after` job**, naming the edge and saying to move the job
  to `needs`:
  - a `needs` reference to it anywhere in the dependent (steps, `env`, `if`, `with`, `outputs`, a reusable workflow
    call's `with:` and `secrets:`, provider blocks), checked in the raw text, so `needs['x']` and `toJSON(needs)` are
    refused too;
  - an artifact download in the dependent (`actions/download-artifact`, any version) when the `after` job uploads an
    artifact it could fetch (`actions/upload-artifact`, or any cigen `artifacts:`): a download with no name or with a
    `pattern` fetches any, and names are compared like cache keys, so an expression counts as a match;
  - a cache the dependent restores whose key, or a `restore-keys` prefix, matches a key the `after` job saves (after
    normalizing the text), and `fail-on-cache-miss: true` or a read of the restore's `cache-hit` against one. A
    dependency cache each job keys on its own lockfile is fine: a miss only costs time;
  - an `after` job that's cigen's own (`cigen_install`, a recorder, a gate);
  - on CircleCI, an `attach_workspace` in the dependent when the `after` job, or anything it requires, persists to the
    workspace itself (cigen's gate markers aside).
    A cigen matrix `after` job is checked per instance; GitHub's own matrix is one job. What cigen can't see (a run step
    that fetches artifacts itself) is documented, and the kept hash covers it.

### Jobs that always run (`always_run`, #35)

`always_run: true` on a job (never a step) runs it on every push: the job gets no skip flow of its own
(`AlwaysRuns::Configured`), records no pass, and the planner leaves it out, so it runs the jobs it `needs` (not those
only in its `after`). It isn't in its hash, so the jobs that need it keep their skip flows. Built (STATUS.md has the
details).

Planned, in a later PR: `always_run` as a list of branches (`always_run: [main]`), so a deploy job runs on every push
to `main` and skips elsewhere. It needs one matcher in the core, shared by both providers, that reads the branch the
way each event names it: a push's branch, a `pull_request`'s head or base ref (which one is the open question), a tag
push (`refs/tags/...`, which matches no branch), and CircleCI's tag pipelines, whose branch is empty. The GitHub
skip step and planner, and CircleCI's setup job, would then decide per run rather than at generation.

Candidate, the other way round: a job that skips on a pass in a scheduled pipeline too, where every job runs today. An
image build job is the case: a nightly schedule would rerun every build, though its tag is already in the registry. A
flag could still rerun it (a weekly schedule that rebuilds the images to pick up base image updates). Until then, the
job's own step can check the registry and push only when the tag is missing.

### Migration from the per-job flow

1. Hash `needs` (done in PR #30) and add `cigen hash --expect` (done).
2. `cigen plan` locally, read-only, with reasons (done for GitHub workflows, hashes only, since the Actions cache
   can't be read from a laptop). This is also the first agent tool in order-of-work item 5.
3. Generate the planner, the job conditions and the gate behind `skip: planner` (done in PR #90, with cigen's own CI
   switched to it). Jobs lose their in-job lookup, early exit and record step: the gate records each planned job that
   succeeded, under the hash the job output, because the Actions cache's entry version hashes the compression method
   (zstd or gzip, by what the runner has), so only a save from the planner's kind of runner (`ubuntu-latest`, or its `planner: { runs_on }`) matches
   its lookup. Keys move to the new format, so the first run after upgrading runs every job. Once cigen's own CI has
   run green on it for a while, `planner` becomes the default and `in_job` the opt-out.
4. The HTTP protocol backend, with a reference server in the repository that the mockci scenarios use. VisualCI
   implements the same protocol, checked by `cigen-store-conformance` (`crates/passstore-conformance`). The reference
   server is built (`crates/passstore`), and so is the client behind the
   trait (`src/store/`), with `cigen plan --github-decide --store-url` (one batched lookup under an overall deadline)
   and `cigen record`, and opt-in config (`pass_store:`) generates both (the GitHub Actions cache stays the default,
   with byte-identical output). Its mockci scenarios, for every failure mode and for fork pull requests, are built
   (`tests/pass_store_planner_scenarios.rs`, `tests/pass_store_gate_scenarios.rs`).
5. S3/R2 (built: `pass_store: { s3 }`), then Redis.
6. CircleCI: the same plan in the setup workflow, under CircleCI parity. Built with the CircleCI cache as the store
   (STATUS.md, `plugins/provider-circleci`); the other stores plug in there too ("Pass stores on CircleCI" above).

What mockci needs first. It already has job `if:`, `needs.<job>.result` and outputs, status functions, and the
skip-when-a-need-failed rule.

- Built: `lookup-only` on `actions/cache/restore`, `github.run_attempt` with "re-run all" and "re-run failed" runs, and
  a checks report of what branch protection sees (success, skipped, failure or pending), so scenarios can assert that
  the gate is the only required check and is never skipped. See MOCK_CI.md.
- Built: the reference store (`crates/passstore`) with down, slow, garbage, wrong-key, error and quota modes, and OIDC
  claims set per run for jobs with `id-token: write`. See MOCK_CI.md.
- Built: fork pull requests (no secrets, no OIDC token; `Simulator::fork_pull_requests`) and the store's tokenless
  read of a public repository's trusted passes. Built: `pull_request_target` for a fork's pull request
  (`Event::PullRequestTarget`: the default branch's workflow, with secrets and an OIDC token, and `actions/checkout`
  building the fork's head when a step asks for it), and `tests/pass_store_pull_request_target.rs`: the fork's code
  mints a token with the job's request and records `main`'s key, and the store refuses it (403), so `main`'s next push
  still runs. Built: environments' deployment branches (`Simulator::environment_branches`), which refuse a job on another ref
  before its first step, `deployment: false` or not. Still to come: a fork's read-only `GITHUB_TOKEN`.
- Built (`tests/planner_scenarios.rs`): a build input change makes the dependent test run; a dependency of a running
  job isn't skipped; a failed lookup and a crashed or missing planner each run everything and end green; the gate
  fails on a failure and is never skipped; "re-run all jobs" runs everything; untrusted triggers record nothing.
- Built (`tests/pass_store_planner_scenarios.rs`, `tests/pass_store_gate_scenarios.rs`): the generated `pass_store`
  workflow against the reference store. `main`'s passes skip `main` and pull requests until an input changes; a pull
  request's never make `main` skip; the store down, slow, garbage, wrong-key, erroring or without OIDC each run every
  job with the gate green, and over quota records nothing; a failed job fails the gate and has no pass; a job without
  its `cigen_passed` or hash isn't recorded; a fork reads a public repository's trusted passes without a token, runs
  everything for a private one, and never asks for a token or records.
- Built (`tests/planner_cancel_scenarios.rs`, with the Actions cache and with `pass_store`): a cancelled planner runs
  no job and leaves no pass; a cancelled job, even one cancelled after its work at the step that marks it passed, has no
  pass, and the job that needs it ends `cancelled`, never skipped; the gate fails on every cancel; and "re-run all jobs"
  or the next run runs whatever didn't finish and skips what did. Concurrency groups (`cancel-in-progress`) aren't
  modelled: mockci runs one run at a time, and what one does to the run it cancels is `cancel_during`.

## Config: one schema, two layouts

Decided December 2026.

- **One schema.** A config is one document. `cigen.yml` holds all of it; `.cigen/` is the same document split into
  files, which the loader merges back into that shape before anything reads it: `config.yml` (and `config/*.yml`
  fragments) for the top level, `workflows/<name>.yml` or `workflows/<name>/config.yml` for a workflow's settings,
  `workflows/<name>/jobs/<job>.yml` for jobs, `commands/<name>.yml` for commands. A repo with both layouts, or a key
  defined in two files, is an error.
- **Strict.** Unknown keys are errors that name the file, the key and the closest valid key. Keys for features that
  were never built (`docker_build`, `architectures`, `resource_classes`, `vars`, `caches`, `output_path`, `dynamic`)
  are errors too, until a module implements them.
- **Escape hatches per provider.** Anything only one provider understands goes in a `github:` or `circleci:` block, at
  the top level, in a workflow or in a job. When cigen generates for a provider, that provider's block is merged in as
  if its keys were written beside it, untouched; other providers never see it. GitHub's `on:`, `permissions` and
  `concurrency` live in the workflow's `github:` block; CircleCI's `resource_class`, `parallelism`, `parameters` and
  `orbs` in `circleci:` blocks.
- **Names.** `needs` for dependencies, `after` for order-only ones, `inputs` for what a job's result depends on (globs, or `@group` references),
  top-level `input_groups`. `requires`, `source_files`, `source_file_groups`, `skip_if`, `trigger`, `runner` and the
  `environment` alias for `env` are removed.

```yaml
# cigen.yml
provider: github
input_groups:
  rust: ['src/**/*.rs', 'Cargo.toml', 'Cargo.lock']
workflows:
  ci:
    github:
      on: { pull_request: {}, push: { branches: [main] } }
    jobs:
      test:
        image: rust:latest
        inputs: ['@rust', 'tests/**']
        steps:
          - run: cargo test
```

## Modules

Modules remove the boilerplate every repo pastes: Rust toolchains and caches, pnpm and Node, Ruby and Bundler,
Playwright, Docker builds with content-based tags, release matrices, deploys, VisualCI uploads. Each module ships its
docs, an agent skill and golden fixtures, and contributes the inputs it knows about (a Rust module adds
`rust-toolchain.toml` and `Cargo.lock`). Modules are listed in a catalogue that CI validates.

Designed December 2026, not built yet.

### Using a module

A job lists its modules under `modules:`. Each item is a module's name, or a one-key map from the name to its
parameters:

```yaml
jobs:
  check:
    image: ubuntu-latest
    modules:
      - rust: { components: [clippy] }
      - node: { path: docs }
    inputs: ['src/**', 'docs/src/**']
    steps:
      - run: cargo clippy --all-targets -- -D warnings
      - run: pnpm --dir docs build
```

- A module adds steps after the checkout and the skip check (a skipped job runs none of them) and before the job's own
  steps, and can add steps after them (CircleCI's `save_cache`). Modules expand in the order listed; the steps they add
  after the job's steps come in reverse order.
- Parameters are strict like the rest of the config: an unknown module or parameter is an error that names the closest
  valid one, and a wrong type says which type is expected. A module can appear twice in a job only with different
  `path`s.
- `packages:` is removed and becomes a renamed-key error ("`packages` is now `modules`"). The GitHub provider's
  hard-coded cargo and pnpm cache steps for `packages: [rust]` and `[node]`, and the protocol's `packages` and
  `package_specs` fields, go with it.
- `uses:` keeps meaning the provider's own reference (a GitHub action) and is passed through. A module is never named
  with `uses:`, so `uses: actions/setup-node@…` and `modules: [node]` can't be confused.
- Later modules that work at a point among the steps (a Docker build, a VisualCI upload) would be a step,
  `- module: docker/build` with `with:`, and modules that create jobs (release matrices, deploys) a top-level key.
  Neither is in the first build.

### What a module is and where it lives

Modules are built into the cigen binary and written in Rust, one directory each:

```text
src/modules/
  mod.rs        the Module trait and the registry, in a fixed order
  rust/
    mod.rs      parameters (a serde struct with deny_unknown_fields), inputs, expansion, unit tests
    README.md   user docs: what it does, every parameter, the output for each provider
    SKILL.md    the agent skill: frontmatter `name` and `description`, then when and how to use it
  node/
  ruby/
```

Rust rather than YAML files because the first modules need logic: choosing npm, pnpm or Yarn from `packageManager` or
the lockfile, reading `rust-toolchain.toml`, failing with a fix when no version is pinned. A YAML module format would
need conditions and substitution, which is the template language the October 2025 rewrite removed. Rust gives typed
parameters and unit tests without a new language. YAML stays data: a project that needs code writes it in `.star`
files in `.cigen/` (#648, the 10 December plan below), a hermetic language whose output is plain config, never
conditions inside YAML. Users write their own reusable steps with `commands:`. No remote
registry is planned; if one comes, its modules would be data pinned by content hash in a lockfile, hashed as below.

**Versions.** Modules carry no version in the config: the cigen release pins them. A breaking parameter change becomes
a strict-schema error with a fix, listed in the release notes. `name@version` stays free for a registry.

**A module's change reaches the job's hash.** For each module a job uses, `cigen hash --job` adds a config entry
`module:<position>:<name>`: the canonical JSON of the module's resolved parameters (defaults filled in, detected values
such as the package manager included) and its expansion for every provider the config names. Any change to what a job
runs (a new step, a bumped action pin, another install command) changes the hash and reruns the job; a cigen upgrade
that changes nothing a job runs keeps its passes. The job's own definition, `modules:` included, is hashed already.

That hash is honest only when the cigen that hashes in CI is the one that generated the committed workflow: a newer
workflow hashed by an older binary would hash steps it isn't running. So the generated skip step passes the digest of
the job's module expansions it was generated with (`cigen hash --job check --modules-digest <digest>`), and `cigen hash`
compares it with its own: on a mismatch it says so and the job runs (principle 3). The planner job will do the same
for every job, after the drift check.

**Action pins.** Every action a module emits is pinned to a full commit SHA. A moving tag (`@v7`) can be moved upstream
without changing any hash, the same false skip as a moving image tag. Each module's README lists the release behind
each SHA, and `scripts/update-module-pins.sh` looks up the latest releases and rewrites the pins; the expansion changes,
so the jobs that use them rerun, which is right.

### What a module expands into

Expansion runs in the core, after loading and before the config is converted for a provider:
`expand(params, provider, project) -> Expansion { before: Vec<Step>, after: Vec<Step> }`. It produces ordinary steps:
`run` steps wherever a shell command does the job, so both providers share them, and provider-native steps otherwise (a
GitHub `uses:` step, a CircleCI `restore_cache`). Providers receive plain steps and need no knowledge of modules.

It stays deterministic because expansion is a pure function of the parameters and the project files it reads
(`rust-toolchain.toml`, `package.json`, which lockfiles exist). It builds steps in a fixed order with ordered maps and
reads neither the environment nor the clock. The golden tests generate each fixture twice, as for everything else.

The `rust` module with default parameters, in a project with `rust-toolchain.toml`:

```yaml
# GitHub Actions
- name: Install Rust toolchain
  run: rustup toolchain install # installs what rust-toolchain.toml names
- name: Cache cargo
  uses: Swatinem/rust-cache@<commit SHA of v2.9.3>
# … the job's steps

# CircleCI
- run:
    name: Install Rust toolchain
    command: rustup toolchain install
- restore_cache:
    keys:
      - cargo-v1-{{ arch }}-{{ checksum "rust-toolchain.toml" }}-{{ checksum "Cargo.lock" }}
      - cargo-v1-{{ arch }}-{{ checksum "rust-toolchain.toml" }}-
# … the job's steps
- save_cache:
    key: cargo-v1-{{ arch }}-{{ checksum "rust-toolchain.toml" }}-{{ checksum "Cargo.lock" }}
    paths: [~/.cargo/registry, ~/.cargo/git, target]
```

### The inputs modules contribute

Each toolchain file belongs to a family, defined in the core (`src/inputs/`) whether or not a module exists for it. A
family's pins and lockfiles are looked for in the project root and at a module's `path`:

- **rust**: `rust-toolchain`, `rust-toolchain.toml` and `Cargo.lock`; used by `cargo`, `cargo-*`, `rustc`, `rustup`,
  `rustfmt` and `cross`.
- **node**: `.nvmrc`, `.node-version`, `package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `bun.lockb` and
  `package.json`'s `packageManager`; used by `node`, `npm`, `npx`, `pnpm`, `pnpx`, `yarn`, `bun`, `bunx` and `corepack`.
- **ruby**: `.ruby-version` and `Gemfile.lock`; used by `ruby`, `gem`, `bundle`, `bundler`, `rake`, `rails`, `rspec`,
  `rubocop` and `irb`.
- **python**: `.python-version`, `Pipfile.lock`, `poetry.lock` and `uv.lock`; used by `python`, `python3`, `pip`,
  `pip3`, `pipenv`, `poetry`, `uv`, `uvx` and `pytest`.
- **go**: `.go-version` and `go.sum`; used by `go` and `gofmt`.
- **java**: `.java-version`; used by `java`, `javac`, `mvn` and `gradle`.
- **php**: `composer.lock`; used by `php` and `composer`.
- **terraform**: `.terraform-version`; used by `terraform`.

`.tool-versions`, `mise.toml` and `.mise.toml` can pin any tool and put shims in front of every command, so they stay
in every job.

The rules, each erring towards including:

1. **By default every job gets every family's files** in the project root, with or without modules. Adding
   `modules: [rust]` to get a toolchain and a cache never changes when a job skips.
2. **A module adds its family's files and its own** (listed per module below), at its `path` and at the project root.
3. **Narrowing is a per-job statement, built** (`src/inputs/narrow.rs`, `src/inputs/families.rs`; the user docs are
   `docs/src/content/docs/inputs.md`, "`toolchains`"). A job narrows only when it lists `toolchains: [..]`. It then
   gets the families it lists, its modules', and those from rule 4. The list is a contract the user vouches for, as
   `inputs` is: cigen doesn't check it, and a script, hook, alias or tool that starts another toolchain's tool unseen
   (`bin/rails assets:precompile` runs `yarn`, a package script runs `napi`, which runs `cargo`) is the user's to list.
4. **A narrowed job gets every family whose command stands as a word in its steps' text**, in the commands it uses,
   the scripts and local actions they name, and the root `package.json` scripts it runs. A plain word match, not a
   parse: it only adds. There is no second shell reader.

**Tried and dropped: a top-level default that infers each job's families** (#348, December 2026). The top-level
`narrow_inputs: true` narrowed a job only when it judged every command the job runs to start no other toolchain: an
allow-list of programs, subcommands and every option of each (about 2,000 lines), package scripts and npm's install
lifecycle read recursively, cargo aliases and package-manager hooks checked. Don't rebuild it:

- **The benefit was small.** Over the corpus (1,150 jobs from the converted projects) it narrowed 5 jobs, none of them a
  toolchain's build or test job. Ordinary jobs (`cargo test`, `npm test`, `rspec`, `pytest`, `go test`) run project
  code, so they never narrowed. It narrowed only `fmt`, `install` and setup commands.
- **Those commands are exactly where the holes are.** Three review rounds each found false skips. The third ran 171
  cases aimed at the allow-lists and found 51, four proven end to end in mockci: `tar xfI vendor/a.tgz tools/unz` (the
  option cluster read only up to its first letter that takes a value), `CARGO_ALIAS_FMT=test cargo fmt --check`, `uv
run python --version` (which syncs and builds a maturin project), and `npm ci` with a root `binding.gyp` (an
  implicit `node-gyp rebuild`). Also: cargo aliases from the environment or a subdirectory's config, `rustup toolchain
link` with `cargo +ci`, unreadable, dotted or deep workspaces, `file:` tarball dependencies, a pnpmfile named in
  `pnpm-workspace.yaml`, `npm_config_*` and `TAR_OPTIONS` in the environment, `git clone --template`, and `python -m`
  with a module in the root.
- A false skip is the worst bug cigen can ship. Every package manager and toolchain can be configured to start another
  through files and environment cigen would have to read in full, so the list can't be finished.

Still to do: a `cigen analyze` rule (`lockfile-of-another-toolchain`) that suggests `toolchains:` per job and says the
user must check what the job's scripts and tools run; `cigen convert` setting it from a `paths` filter, printing which
jobs it narrowed and why.

### Floating toolchains (#46)

Floating Rust channels are resolved at hash time, and scheduled runs never skip: built in PR #83 and described in
STATUS.md and the skipping docs. What's left:

- **Outside the hash, and documented:** the runner image (`ubuntu-latest`) and tools a step installs without a version
  (`cargo install cargo-fuzz`). Pinning them is what makes skipping safe. Floating container tags are next (below).

A time bucket in the hash was rejected: a release inside the bucket false-skips until it ends. Refusing to skip any job
with a floating pin can't false-skip either, but the rust module's default is `stable`, so most Rust jobs would never
skip.

#### Resolving a Rust channel once per pipeline (known problem 31)

Built as designed below, with the toolchain check (a CircleCI `parallelism` job's recorder checks each container's
toolchains); STATUS.md (known problem 31) says what it does and its limits. The design is kept as the record.

Every `cigen hash` that meets a floating Rust channel fetches `dist/channel-rust-<channel>.toml.sha256` from
`static.rust-lang.org` (5 seconds, once per process). Under the planner that's the plan job and then each job's own
hash step, so:

- **A runner that can't reach the dist server runs every Rust job, every time.** A self-hosted runner without that
  egress, or a short outage, gives each job a hash used once, with a warning. The plan job usually runs on a
  GitHub-hosted runner that can reach it; the jobs often don't.
- **A release between the plan and the job gives the job a different hash from its plan.** The job records under
  its own hash, so it's not a false skip, but `cigen hash --expect` calls the difference "a cigen bug": it excuses
  moved image tags only.
- **One fetch per job** where one per pipeline would do.

The `node` module already has the fix: the plan passes each job the releases it resolved (`node_releases_<name>`,
`cigen hash --node-releases`), and the job hashes those. Rust channels take the same path.

**Proposal.**

- **GitHub with `skip: planner`:** the plan writes `rust_channels_<name>` beside `node_releases_<name>` for each
  planned job that has a floating channel: a JSON object of channel → the sha256 it hashed
  (`{"stable":"3f…"}`). The job's hash step passes it as `CIGEN_RUST_CHANNELS`, and `cigen hash` hashes those
  checksums without fetching. A channel the plan didn't pass, or a value that isn't 64 hex digits, is resolved by the
  job itself, with a warning, as a bad Node release is today.
- **CircleCI:** the setup job's `cigen plan` writes `CIGEN_RUST_CHANNELS` into each planned job's `environment` in
  `planned.yml`. The generated hash command doesn't change. An unplanned pipeline (`skip_cache`, or a schedule once
  that lands) has no such variable, so its jobs resolve their own, as now.
- **The in-job flow (`skip: in_job`)** has no plan, so it keeps fetching. skipping.md names its two ways out: the
  planner, or a mirror of the dist server in `CIGEN_RUST_DIST_URL`, which already exists.
- **`--expect`:** a channel the job resolved itself (none was passed, or the value was bad) is a reason a hash can
  differ from its plan, like a moved image tag, so the warning names it instead of calling it a bug.

**Why this can't false-skip.** The job hashes the manifest its plan saw, then installs the toolchain itself
(`rustup toolchain install`, then `rustup update` on the channel). If a release ships in between, the job tests the
new toolchain and records the pass under the old manifest's hash. The next plan resolves the new manifest, finds no
pass under it, and runs the job: a later plan resolves the manifest the job installed or a newer one, never the older
one, so the only cost is that rerun. A planner value is trusted as it is for Node: it comes from the
same workflow run, and a job that disagrees with it can only rerun, never skip.

**The other direction: the job tests an older toolchain than it hashed.** This one is open today too. The job's
rustup can read a stale manifest (a CDN or a mirror that lags, or a toolchain already on a self-hosted runner that
`rustup update` fails to move, which it reports only as a warning), test the old toolchain, and record the pass under
the new manifest's hash. Every later plan would then skip on a toolchain nobody tested. So before recording, the job
checks that the toolchain it used is the one it hashed:

- rustup keeps, for each toolchain it installs or updates, the sha256 of the channel manifest it downloaded:
  `$RUSTUP_HOME/update-hashes/<channel>-<host>` (`~/.rustup` by default) holds its first 20 hex digits. Checked on
  5 December 2026 with rustup 1.29.3: `update-hashes/stable-x86_64-unknown-linux-gnu` held `5b7037aed7436905b9c8`, and
  `dist/2026-11-27/channel-rust-stable.toml.sha256` was `5b7037aed7436905b9c8ebc5…`. The manifest rustup stores in the
  toolchain (`lib/rustlib/multirust-channel-manifest.toml`) is written back out by rustup, not kept as
  downloaded, so its sha256 matches nothing on the server and can't be used.
- The hash step writes the checksum it hashed for each channel as an output. The job's record step compares each with
  its `update-hashes` file (the host from `rustup show`'s "Default host"). On a mismatch, or no file, it records
  nothing and warns, naming the channel and both checksums, so the next run reruns the job. The job's own result
  doesn't change.
- The same check runs in the in-job flow and on CircleCI: it's in the record step, not the plan.

**Rejected.**

- Falling back to the last checksum that resolved (kept in the pass store) when the fetch fails: if a release shipped
  while the dist server was unreachable, every job would skip on the old toolchain's passes.
- Hashing `rustc --version` after installing: the skip check runs before any of the job's steps, and installing first
  costs the time the skip saves.
- Refusing to skip a job with a floating channel: the rust module defaults to `stable`, so most Rust jobs would never
  skip (as "Floating toolchains" above says).

**Tests first.**

- mockci, GitHub, `skip: planner`: the plan resolves `stable` from a `file://` dist (`CIGEN_RUST_DIST_URL`), and the
  job's environment points at a missing one. The job hashes the plan's checksum, matches the plan's hash, passes,
  and the next push skips it. Publishing a new `stable` manifest reruns it. Making the job fetch again fails the test.
- The same on CircleCI through `planned.yml`'s `environment`.
- A malformed planned checksum: the job resolves the channel itself and warns. With its dist unreachable too, it
  runs.
- A release between the plan and the job: the job records under the plan's hash, and `--expect` doesn't warn.
- The in-job flow is unchanged: an unreachable dist runs the job and warns.
- A stale toolchain: the dist serves manifest B to the hash and A to the job's rustup (a fake rustup's `update-hashes`
  holding A's checksum). The job passes, nothing is recorded, a warning names both checksums, and the next push runs
  it. Then rustup gets B, the job passes and records, and the push after skips. On GitHub with the planner, in the
  in-job flow, and on CircleCI. Removing the check fails the test.
- The rendered outputs and env lines are exact, with GitHub's expression braces checked.

**Docs.** skipping.md's floating section (the planner passes Rust channels too; runners without access use the planner
or a mirror; a job whose rustup installed a different manifest from the one it hashed records no pass), STATUS
known problem 31 (what's left: the in-job flow, toolchains a step installs, replay's release
list; no renumbering), cli.md for `CIGEN_RUST_CHANNELS`, and the CHANGELOG.

#### Moving image tags (known problem 1)

A job's `image` is hashed as the text of its definition, so when `rust:latest` or `postgres:17` moves to a new image,
a job that passed on the old one skips on the new one: a false skip. The fix is the floating toolchains' design: resolve
the tag to the digest the registry gives now, when hashing, and fail open.

**Status.** Built in two PRs. The first resolves and hashes the digests, fails open, fills in GitHub matrix values,
models replay and documents the window between the pull and the hash step; under the planner a tag that moves after the
plan gives the job its own hash, so it runs. Next: running the image the hash names (the planner's outputs and
CircleCI's `planned.yml` below), which closes that window.

**What's resolved.** Every image reference a job runs in or beside, on either provider: a GitHub job's container (its
`image` when it isn't a runner label, or `github: { container: }`), its services (the `services` module's and its own
`github: { services: }`), and a CircleCI job's docker images (primary and services). Each becomes a
`FloatingPin::image(reference)`, outside the modules digest like the other pins. Left as text:

- a reference with a digest (`postgres:17@sha256:…`), which is exact already;
- a runner label (`ubuntu-latest`): no registry has it. The runner's `ImageOS` and `ImageVersion` variables could be
  hashed by the hash step; that's a separate item;
- nothing else. A cigen `matrix:` substitutes its values before hashing, so its images are resolved. In a job that runs
  GitHub's own matrix, `${{ matrix.<key> }}` in an image is filled in from the entry the hash step passes
  (`--matrix`), and the result is resolved too. Any other expression in an image (`${{ vars.IMAGE }}`,
  `${{ inputs.image }}`, `${{ env.IMAGE }}`) names a value cigen can't see, so the job always runs, with a warning.

**The lookup** (OCI distribution spec 1.1, checked against Docker Hub and GHCR on 4 December 2026):

1. Parse the reference the way Docker does. A first component with a `.` or `:`, or `localhost`, is the registry;
   otherwise it's Docker Hub, at `registry-1.docker.io`, and a one-part name gets `library/`. No tag means `latest`.
2. `HEAD https://<registry>/v2/<name>/manifests/<tag>`, with `Accept` listing the OCI image index, Docker's manifest
   list, the OCI image manifest and Docker's v2 manifest. The digest is the `Docker-Content-Digest` header. For a
   multi-platform image it's the index's digest, which changes when any platform's image does: a rerun can be
   unneeded, never missed.
3. A `401` carries `WWW-Authenticate: Bearer realm="…",service="…",scope="repository:<name>:pull"`. cigen gets an
   anonymous token from `<realm>?service=<service>&scope=<scope>` (the JSON's `token`, or `access_token`) and repeats
   the HEAD. Docker Hub's realm is `https://auth.docker.io/token` and GHCR's is `https://ghcr.io/token`; both gave
   public images a token without credentials.
4. `localhost` and `127.0.0.1` registries are reached over `http`, as Docker does, which is also how the tests run one.

Docker Hub doesn't count a HEAD against its pull limit ("Using GET emulates a real pull and counts towards the limit.
Using HEAD won't.", from [its usage page](https://docs.docker.com/docker-hub/usage/pulls/); the `ratelimit-remaining`
header stayed at 100 after one). Each distinct reference is looked up once per process, with the short live timeout
Node's index uses (5 seconds), so a job with services, or a plan of many jobs, makes one lookup per image.

**Fail open.** A lookup that fails (no network, a timeout, a `404`, or a private image anonymous access can't read)
hashes a value used once, so the job runs, with a warning that names the image and why. A private image can't skip
until it's pinned by digest, and the warning says so. Later: credentials, such as `GITHUB_TOKEN` for GHCR images.

**Running the image the hash names.** The hash only helps if the job runs that image:

- **GitHub with `skip: planner`:** the plan resolves each planned job's images and writes them as outputs
  (`image_<job>`, with one per service), and the job's `container.image` and service images read
  `${{ needs.cigen_plan.outputs.image_<job> || '<reference>' }}`, so it runs the digest its plan hashed even if the
  tag moves before the job starts. GitHub allows `needs` in `jobs.<id>.container` and `services` (its contexts
  reference).
- **GitHub with `skip: in_job`:** the runner pulls the container before any step, so the hash step resolves the tag
  moments after the pull. If the tag moves in those seconds, the job runs on the old image and records a pass for the
  new digest, and the next run on the new image can skip. skipping.md says so plainly. The first PR leaves this window
  open under the planner too (pinning by digest closes it); the planner's outputs above, in the second PR, close it
  there, and `skip: planner` becomes the fix skipping.md names.
- **CircleCI:** the setup job's `cigen plan` resolves each planned job's images and writes each into `planned.yml` as
  `<name>@sha256:<digest>`, which CircleCI accepts ("You can specify image versions using tags or digest", from its
  configuration reference). The job then runs exactly the image it was hashed with. The `node` and `ruby` modules keep
  refusing a moving tag on CircleCI: they check that the tag names an exact Node or Ruby version, which a digest
  doesn't tell, and a digest-pinned image only has to match, as today.

**Replay.** No registry keeps a tag's history: the OCI spec has none, and Docker Hub's tag API gives the current
`digest`, `last_updated` and `tag_last_pushed`. So replay can't resolve a tag as of a commit's date, and its figures
are published, so it doesn't guess in the direction that flatters cigen: by default a job whose image or service uses
a moving tag counts as running on every commit, and a note names those jobs. `--assume-fixed-images` counts the tags as
never changing instead, for an upper bound, and the note says that overstates skips. For a Docker Hub image whose
`tag_last_pushed` falls inside the replayed range, the note says the tag moved at least once then.

**Hashes change once.** Every job with a container image or service that isn't digest-pinned gets a new hash once on
upgrading, and again each time its tag moves. CHANGELOG says so.

**Tests first.**

- Unit: reference parsing (Docker Hub short names, `library/`, a registry with a port, a digest, no tag), parsing the
  `WWW-Authenticate` challenge, and the token's two JSON forms.
- A fake registry on `127.0.0.1` (a `TcpListener`, as `tests/store_http.rs` uses) answers the challenge, the token and
  the HEAD, and its digest can be changed. The mockci test, whose job runs in `127.0.0.1:<port>/app:latest`: the job
  passes, then skips; the tag's digest moves and the next run runs; moving it back skips. With the registry stopped,
  the job runs and warns. Hashing the reference as text again fails the test.
- Planner: the planned job's container reads the digest its plan hashed, even after the tag moves between the plan and
  the job.
- CircleCI: `planned.yml` names the image by digest, and a moved tag reruns the job.
- Replay: by default a job with an image tag runs on every commit and the note names it; with `--assume-fixed-images`
  it skips, and the note says the estimate is high.
- In a job that runs GitHub's own matrix, an image from `${{ matrix.image }}` resolves the entry's tag, and moving it
  reruns that entry. An image from `${{ vars.IMAGE }}` always runs the job, with a warning.
- Planner: the rendered container line is exactly `${{ needs.cigen_plan.outputs.image_<job> || '<reference>' }}`, two
  braces a side.

Docs: skipping.md's floating section (with the in-job window and `skip: planner` as its fix), STATUS known problem 1
(the moving-tag sentence replaced by what's left: the in-job window, private images, and runner images such as
`ubuntu-latest`, still unhashed; no renumbering), replay's caveats and `--assume-fixed-images`, and the CHANGELOG.

#### Scheduled pipelines on CircleCI

**Built in mockci, not yet verified against CircleCI.** The setup job's run-everything route, the
`scheduled_pipeline_signal` setting and mockci's model of the trigger values are in (`setup_job.rs`,
`tests/circleci_scheduled_pipelines.rs`). What's left is the throwaway-project check below, before a release settles
the default. The rest of this section is the design as agreed.

A scheduled run never skips on GitHub Actions. On CircleCI it still does: the setup workflow plans a scheduled pipeline
like any other, so a nightly schedule that exists to catch a new compiler or a republished image skips every job whose
hash already passed, and tests nothing. That's a false skip under the wrong trigger, the same class as #87.

**Proposal.** The setup job's `Plan jobs` step already has one way to run everything: the `skip_cache` pipeline
parameter copies `main.yml` to `planned.yml` unplanned. A scheduled pipeline takes that path too, and its jobs record
their passes as usual, as on GitHub. Pushes after it skip as before.

**Whose passes it can see.** CircleCI's pass keys are scoped by branch, and the setup job looks up its own branch's
key and then `main`'s. A scheduled pipeline on `main` records its passes under `main`'s key, so a pull request branch
whose lookup falls back to `main` sees them, the same as a pass from a push to `main`. A schedule on another branch
records under that branch only.

**Telling a scheduled pipeline apart.** CircleCI has three pipeline values for it, none available everywhere (from
CircleCI's [pipeline values reference](https://circleci.com/docs/reference/variables/), read 4 December 2026):

| Value                    | Scheduled when | Where it exists                                                      |
| ------------------------ | -------------- | -------------------------------------------------------------------- |
| `pipeline.trigger.type`  | `schedule`     | Cloud: GitHub App, GitHub OAuth, GitHub Enterprise Server, Bitbucket |
| `pipeline.event.name`    | `schedule`     | Cloud: the same                                                      |
| `pipeline.schedule.name` | not empty      | Cloud and Server: GitHub OAuth and Bitbucket, not GitHub App         |

`pipeline.trigger_source` (`scheduled_pipeline`) is deprecated, and CircleCI ends it on 21 September 2026. Its
[end-of-life notice](https://circleci.com/changelog/eol-notice-for-some-pipeline-values-starting-with-pipeline), updated
on 10 July 2026, moved that date from 1 August 2026, and CircleCI's
[migration article](https://support.circleci.com/en/articles/16098920-migrating-from-pipeline-trigger_source-to-pipeline-trigger-type)
maps `scheduled_pipeline` to `pipeline.trigger.type` `schedule`.

A config can't safely name both. CircleCI refuses to compile a config that names a pipeline value its pipeline
doesn't define ("Unknown variable(s): …"; seen in
[this CircleCI community thread](https://discuss.circleci.com/t/the-config-fails-if-i-use-some-pipeline-values/50591),
with values the project's integration doesn't provide), so naming
`pipeline.schedule.name` would break GitHub App pipelines, and `pipeline.trigger.type` would break Server.

So the step checks one, chosen by a `circleci:` setting (`scheduled_pipeline_signal`, name to settle):

- **Default, `pipeline.trigger.type`:** `[ "<< pipeline.trigger.type >>" = schedule ]`. Every Cloud pipeline type
  defines it.
- **`pipeline.schedule.name`**, for Server: `[ -n "<< pipeline.schedule.name >>" ]`.
- **`none`**, for GitLab: no check, so the config compiles and scheduled pipelines skip as before.

The wrong choice is meant to fail loudly, with CircleCI refusing to compile the config, but CircleCI's docs don't
confirm the refusal: they also say pipeline values can be used without declaring them, and that an empty one under
`environment:` becomes `<nil>`. If an undefined value is filled in as empty, the wrong choice never detects a schedule,
and scheduled pipelines skip as before. Either way nothing runs less than before. GitLab-connected projects define
neither value; only the deprecated `pipeline.trigger_source` would cover them. A pipeline parameter the
schedule passes (`scheduled: true`) was considered and rejected as the signal: one schedule set up without it skips
silently.

**Not yet verified against CircleCI.** The compile check couldn't run on 4 December 2026: the CircleCI token meant for
it hasn't been stored yet, so no config naming `pipeline.trigger.type` or `pipeline.schedule.name` was compiled. Even
with a token, the compile API may not reproduce the refusal, since it doesn't know which pipeline type or trigger a
real pipeline has. No CircleCI Server instance is available, so everything above about Server is from the docs and
unverified.

So implementation starts by checking with a throwaway Cloud project: one GitHub App pipeline and one GitHub OAuth
pipeline, each with a schedule, whose config names `pipeline.trigger.type` and then `pipeline.schedule.name`. Record
which compile and what each holds on a scheduled run and on a push, then settle the default. That includes a GitHub App
project whose config names `pipeline.schedule.name`: whether CircleCI refuses it or fills it in as empty. And a
multi-line pipeline parameter value: if CircleCI substitutes before parsing the YAML, a value with a newline lands in a
block scalar at column 0 and breaks its indentation (the setup job's parameters step reads each value from one). Server stays unverified
until someone has an instance; the docs page says so.

**Test first.** mockci's CircleCI mode fills in `pipeline.trigger.type`, `pipeline.event.name` and
`pipeline.schedule.name` from the event: an `Event::OnBranch { name: "schedule" }` gives `schedule`, `schedule` and a
schedule name, and a push gives its integration (`github_app`), `push` and empty. mockci refuses a value the
pipeline type doesn't define, as CircleCI does. The end-to-end test: a job passes on a push, a scheduled pipeline at
the same commit runs it and records its pass, and the push after that skips it. Docs: skipping.md's CircleCI limits and
"Scheduled runs" lose their CircleCI caveat, and STATUS known problem 31 loses its last sentence.

### The catalogue

The registry in `src/modules/mod.rs` is the catalogue. `tests/module_catalogue.rs` checks that every module:

- has `README.md` and `SKILL.md`, the skill's frontmatter `name` matching the module and with a `description`;
- documents exactly its parameters in its README's parameter table (the names come from the module's `parameters()`
  metadata, which also drives its error messages);
- has a golden fixture, `integration_tests/module_<name>/`, that generates every provider it supports;
- emits only actions pinned to commit SHAs;
- expands with default parameters into a GitHub workflow that mockci's strict parser loads.

The index, `src/modules/README.md` (each module's name, summary, family, providers and parameters), is generated from
the registry and checked like a golden file (`CIGEN_UPDATE_GOLDEN=1`). The cigen.dev docs and the skills shipped with
the CLI come from the module directories; `cigen modules list` and `cigen modules show <name>` print the registry.

Every module has scenarios in `tests/module_scenarios.rs`: changing an input the module contributes reruns a job that
uses it. Narrowing is tested in `tests/narrow_inputs.rs`. mockci runs `run` steps on the host, so the scenarios stub the setup
actions (`Simulator::stub_action`) and put fake `rustup`, `pnpm` and `bundle` commands first on the `PATH`, which needs a
small mockci addition.

### The first modules

**`rust`**: installs the toolchain and caches cargo's downloads and `target/`.

| Parameter    | Default                                                             | Meaning                                                                    |
| ------------ | ------------------------------------------------------------------- | -------------------------------------------------------------------------- |
| `toolchain`  | what `rust-toolchain.toml` or `rust-toolchain` names, else `stable` | a channel or version; setting it when a file exists is an error (two pins) |
| `components` | `[]`                                                                | added to the file's, such as `[clippy, rustfmt]`                           |
| `targets`    | `[]`                                                                | added to the file's, such as `[x86_64-unknown-linux-musl]`                 |
| `cache`      | `true`                                                              | cache the cargo registry, git dependencies and `target/`                   |
| `path`       | `.`                                                                 | the workspace root, where `Cargo.lock` is                                  |

- Inputs: the rust family, `Cargo.toml`, every tracked `**/Cargo.toml`, `.cargo/config.toml` and `.cargo/config`.
- Both providers: a run step, `rustup toolchain install` (from the file, or with `--profile minimal`, `-c` and `-t` for
  a channel), then `rustup component add` and `rustup target add` for extra components and targets on a file's
  toolchain. GitHub's runners and the Rust images ship rustup.
- GitHub caches with `Swatinem/rust-cache` (`workspaces: <path>`); CircleCI with `restore_cache` and `save_cache`,
  keyed by `{{ arch }}`, the toolchain file and `Cargo.lock`, with a prefix fallback.

**`node`**: Node, a package manager, a frozen install and its download cache.

| Parameter         | Default                                                                         | Meaning                                           |
| ----------------- | ------------------------------------------------------------------------------- | ------------------------------------------------- |
| `version`         | `.nvmrc` or `.node-version` at `path` or the root, else an error                | a version, or `preinstalled` for the image's Node |
| `package_manager` | `package.json`'s `packageManager`, else the one lockfile present, else an error | `npm`, `pnpm` or `yarn` (Bun later)               |
| `install`         | `true`                                                                          | run a frozen install                              |
| `cache`           | `true`                                                                          | cache the package manager's downloads             |
| `path`            | `.`                                                                             | the directory holding `package.json`              |

- Inputs: the node family, `package.json`, every tracked `**/package.json`, `pnpm-workspace.yaml`, `.npmrc`,
  `.yarnrc.yml`, `.yarnrc`, `.yarn/patches/**`, `.yarn/releases/**` and `patches/**`.
- pnpm and Yarn need a version in `packageManager` (Corepack's convention); without one, generation fails and says to
  add it. Two lockfiles without `packageManager` is an error that names both.
- Install commands: `npm ci`, `pnpm install --frozen-lockfile`, `yarn install --immutable` (Yarn 2+) or
  `yarn install --frozen-lockfile` (Yarn 1), prefixed with `cd <path> &&` when `path` isn't `.`.
- GitHub: `pnpm/action-setup` for pnpm, then `actions/setup-node` with `node-version-file` or `node-version`,
  `cache: <package manager>` and `cache-dependency-path` set to the lockfile, then the install.
- CircleCI: Node comes from the job's image. When the image is `cimg/node` or `node` and its tag doesn't start with the
  pinned version, generation fails and says which to change; any other image needs `version: preinstalled`. Then the
  package manager at the `packageManager` version, `restore_cache` keyed by `{{ arch }}` and the lockfile, the install,
  and `save_cache` of a fixed store directory.

**`ruby`**: Ruby, Bundler, a frozen `bundle install` and the gem cache. Built: STATUS ("What works") and
`src/modules/ruby/README.md` describe it, and differ from this design where noted below it.

| Parameter     | Default                                                                  | Meaning                                                              |
| ------------- | ------------------------------------------------------------------------ | -------------------------------------------------------------------- |
| `version`     | `.ruby-version` or `.tool-versions` at `path` or the root, else an error | a version, or `preinstalled` for the image's Ruby                    |
| `install`     | `true`                                                                   | run `bundle install` with the lockfile frozen                        |
| `cache`       | `true`                                                                   | cache installed gems                                                 |
| `without`     | `[]`                                                                     | Bundler groups to leave out (`BUNDLE_WITHOUT`)                       |
| `path`        | `.`                                                                      | the directory holding the `Gemfile`                                  |
| `save_branch` | `main`                                                                   | on CircleCI, the only branch whose saved gems other branches restore |

- Inputs: the ruby family, `Gemfile`, `gems.rb`, `gems.locked`, `*.gemspec` and `.bundle/config`.
- GitHub: `ruby/setup-ruby` with `working-directory: <path>`, `bundler-cache` when installing with the cache (it runs
  a frozen install and caches it), `ruby-version` only when set as a parameter (it reads the version files itself), and
  `BUNDLE_WITHOUT` in the step's env. Installing without the cache adds a run step, `bundle install`, with
  `BUNDLE_FROZEN=true`.
- CircleCI: Ruby from the image, checked against the pin as for Node (`cimg/ruby`, `ruby`); `restore_cache` keyed by
  `{{ arch }}`, the Ruby version file and `Gemfile.lock`; `bundle config set --local path vendor/bundle`, `frozen true`
  and `without`, then `bundle install`; `save_cache` of `vendor/bundle`.
- As built: GitHub sets `ruby-version` unless the version file is in `path` (setup-ruby reads it there, but not a root
  file from `path`), writes Bundler's settings to `$GITHUB_ENV` so later steps agree, and caches with
  `actions/cache` rather than `bundler-cache`, which saves under untrusted triggers; the save follows kache's rule
  (trusted triggers only). CircleCI sets Bundler's settings in `$BASH_ENV` rather than writing `.bundle/config` (an
  input), keys the cache by the exact Ruby the image runs and its OS release rather than the version file, needs an
  image tag with an exact version (a `3.4` tag moves under the same text), and saves per branch, restoring only the
  branch's own or `save_branch`'s gems. Nightly builds and `system` are refused, and path gems' gemspecs are inputs.

**`kache`**: the [kache](https://github.com/kunobi-ninja/kache) build cache for a job's Rust compiles. Built (PR #89):
STATUS ("What works") and `src/modules/kache/README.md` describe it. The rules it keeps, for any cache module that
follows:

- **The skip decision never reads the cache.** `cigen hash` runs before kache is installed, and the store is never an
  input. What decides a skip is the job's inputs, its definition and its modules' expansions, kache's pinned version
  among them, so an upgrade is a hash change rather than a silent change of what runs.
- **A miss or a broken setup only costs time.** A miss compiles; a setup that fails at any point leaves `RUSTC_WRAPPER`
  unset (GitHub: a fallback step clears it; CircleCI: it's set only after the install checks out). A wrapper that
  installed but then fails a compile fails the job: a red run, never a false green.
- **Only trusted runs write what `main` reads.** On GitHub, `save_branch` saves only under a trigger in
  `cigen::github_events`, the same list as pass records. On CircleCI every branch saves under a key of its own and every
  branch but `save_branch` empties the store first; restores read only `save_branch`'s keys. A branch that edits its own
  config can still write under those keys (STATUS known problem 28), which a store only `main`'s CI can write would
  close.
- **One store per job**, because a cache key is written once.
- **Downloads are checked against pinned checksums** for the default version.

- **A remote is written only by trusted runs, enforced by the store.** Built: an S3-compatible `remote`. On GitHub the
  write keys live in an environment the job names only on a push to `save_branch` (the pattern for S3 and Redis pass
  stores below), every other run gets read-only keys, and the bucket's policy is the boundary. On CircleCI the
  read-only setting is in the generated config, so known problem 28 applies.

Not yet: other remotes (GCS, OCI), Windows runners (cigen's skip steps can't run there yet), C/C++ caching.

**`mirror` (candidate)**: every image CI pulls comes from the repository's own copy on GitHub's container registry,
pinned by digest, so an outage or rate limit at Docker Hub (or any upstream registry) can't fail CI. Planned after
VisualCI moves onto cigen (see "Order of work"); GitHub only at first.

Images reach a job in five ways, and the module covers each: service containers, the job's `container:`, `docker run`
in a step, BuildKit builds, and the `FROM` lines of the Dockerfiles those builds use. It generates:

- **`.github/mirror.txt`**, the list of images: one line per image, with the `name:tag` CI uses and the
  `source@digest` it was copied from. The digest is the source's `linux/amd64` image manifest
  (`crane digest --platform linux/amd64`), not its multi-platform index: copying a whole index multiplies the private
  registry's storage, about tenfold in one real case, mostly Windows layers. A platform column can come later, if arm64
  runners need one. The list is an input of every job that pulls a listed image, so moving an image to a new digest
  reruns them, where today a moving tag is hashed as written (STATUS known problem 1).
- **A mirror workflow** that runs only on `main`: it copies each listed image with `crane copy` (with retries) to
  `ghcr.io/<org>/<repo>/mirror/<name>:<tag>`, checks that the copy's digest matches the list, runs again weekly to
  repair anything missing, and deletes copies no longer listed once they're a week old. Because the repository's own
  workflow creates the packages, the repository gets read access to them without any package settings, and a pull
  request from a fork can pull them with its read-only token.
- **Credentials and permissions**: `packages: read` on every job that pulls, `credentials` on its services and
  `container:`, and a `docker/login-action` step before any step that pulls.
- **BuildKit**: `build-contexts` that point each Dockerfile `FROM` at its mirror, so the Dockerfiles stay as they are
  and a local build still pulls from Docker Hub; `driver-opts` for `docker/setup-buildx-action` so the builder pulls
  through the same login.
- **A pull helper for `docker run`**: a step that pulls the mirrored image with backoff before the command runs.

Open questions: how the list is kept in step with the images a config names (generated from the config, or checked
against it by `cigen validate`); what happens before the first mirror run on a new repository or a new image (fall
back to the source, or fail with the fix); and CircleCI, whose jobs would need a registry login of their own.

### Building it

Small pull requests, each with its tests and STATUS.md:

1. The `modules:` key, the registry, parameter validation and errors, expansion before conversion, the hash entry, and
   the `rust` module with its fixtures and scenarios. `packages:` becomes a renamed-key error, and the
   protocol's `packages` and `package_specs` fields and the GitHub provider's package cache steps are removed.
2. Families and the per-job `toolchains` opt-in (`src/inputs/`), with scenarios for each rule above.
3. The `node` module.
4. The `ruby` module.
5. cigen's own `.cigen/` moves to `modules: [rust]` and `modules: [node]`.

## Testing: the mock CI platform

An in-house, test-only CI simulator, so bugs like the constant skip-cache key are caught before users hit them:

- Models the provider behaviour cigen relies on: `${{ }}` expressions, `needs`, `if`, job outputs, cache scoping by
  branch, exact and prefix cache hits, eviction, fork permissions, and CircleCI's setup workflows and `$BASH_ENV` (built: MOCK_CI.md, "CircleCI mode").
- Runs generated steps as real shell commands and records pipelines, workflows, jobs, cache hits and skips in SQLite.
- Scenario tests assert behaviour across runs ("change only a Rust file: clippy must run"; "a fork writes no pass
  record"; "after a merge, `main` reuses the pull request's results for the same tree").
- A conformance job runs the same scenarios on real GitHub Actions and Blacksmith and compares results, so the mock
  can't drift into encoding our own misunderstandings.
- It stays a test harness: no UI, no scheduler, no remote runners.

## Installing cigen on the runner

Generated workflows download the release that generated them and check it against the release's `.sha256`. That
catches a corrupt or truncated download, but the checksum comes from the same release, so it can't tell a replaced
release from a real one (STATUS known problem 19). Two ways to check where the binary came from:

- GitHub artifact attestations: `release.yml` attests each archive, and the install step checks the attestation.
- `cigen generate` embeds the expected checksums of its own released version (four, one per target) in the step, so
  the release's own `.sha256` is no longer trusted.

## Windows runners (#45)

A job on a Windows runner never skips today: the generated steps are POSIX shell, GitHub runs a step without `shell:`
on Windows with PowerShell, and there's no Windows release to install. Replay counts those runs as always running, and
they're most of what neither case study can save (ripgrep's three Windows entries run on every push). This is GitHub
Actions only; CircleCI's Windows executors come later (below).

**What the runners have.** Read from the runner image docs on 4 December 2026, not from memory:

- `windows-latest` is Windows Server 2025
  ([readme](https://github.com/actions/runner-images/blob/main/images/windows/Windows2025-Readme.md), image
  20261129.346.1): Git 2.56.1.windows.1 with Git Bash (`C:\Program Files\Git\bin\bash.exe`, Bash 5.3), PowerShell
  7.6, 7zip, zstd and Rust 1.100.1.
- `windows-11-arm` is GitHub's partner image
  ([readme](https://github.com/actions/partner-runner-images/blob/main/images/arm-windows-11-image.md)): Git
  2.52.0.windows.1, Bash 5.2, PowerShell 7.4 and Rust 1.92.0. The readme doesn't say where Git Bash is: check that
  first.
- GitHub's [`shell: bash`](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax) on
  Windows is Git for Windows' bash, run as `bash --noprofile --norc -eo pipefail {0}`; the default shell there is
  `pwsh`.
- The image installs Git with symlinks enabled (`/o:EnableSymlinks=Enabled` in
  [Install-Git.ps1](https://github.com/actions/runner-images/blob/main/images/windows/scripts/build/Install-Git.ps1)) and
  sets nothing about line endings, so `core.autocrlf` is Git for Windows' default, `true`. The installer default and
  [Rust's CI](https://rust.googlesource.com/rust/+/HEAD/src/ci/scripts/disable-git-crlf-conversion.sh), which turns
  it off because the Windows image has it on, agree; the first implementation step confirms it on a runner.

**Confirmed on both images** by a throwaway run on 4 December 2026
([run 47351477475](https://github.com/DocSpring/cigen/actions/runs/47351477475)):

- `core.autocrlf` is `true` and `core.symlinks` is `true`, both from `C:/Program Files/Git/etc/gitconfig`; a checkout
  sets `core.ignorecase` to `true` in `.git/config`. Checked-out text files have CRLF (`install.sh` starts
  `#!/bin/sh\r\n`).
- `bash` in a step is `C:\Program Files\Git\bin\bash.exe`, Bash 5.3.15, on both, and PowerShell is 7.6.10 on both
  (the Arm readme lags: it lists Bash 5.2 and PowerShell 7.4).
- Git Bash has `curl`, `tar` (GNU tar 1.35), `sha256sum`, `cut`, `awk` and `unzip`; it has no `wget` or `shasum`.
- `RUNNER_TEMP` is `D:\a\_temp`, and `mkdir -p "$RUNNER_TEMP/cigen/bin"` works.
- `uname -s` is `MINGW64_NT-10.0-26100` on `windows-latest` and `MINGW64_NT-10.0-26200-ARM64` on `windows-11-arm`.
  On Arm, Git Bash runs emulated as x64: `uname -m` says `x86_64` and `PROCESSOR_ARCHITECTURE` says `AMD64`. Only
  `uname -s` tells them apart.

**The generated steps.** Every step cigen adds to a GitHub job (install, hash, skip, record, and the run steps modules
add) gets `shell: bash`, on every runner, except in a job with a `container:`. Linux and macOS already run `run:` steps
outside a container with bash, so their behaviour stays the same, and a job whose runner is a matrix expression
(`runs-on: ${{ matrix.os }}`, GitHub's matrix passed through) needn't be told apart. A container job (GitHub runs them
only on Linux) runs a step without `shell:` with `sh` in the container, while `shell: bash` there fails if the image
has no bash (alpine, busybox), so its steps say no shell and stay `sh`-compatible (`Job::runs_in_github_container`;
the modules digest covers the difference). Steps the user wrote keep their own shell. The scripts are written for Git Bash too: paths
through `$RUNNER_TEMP`, which Git Bash accepts as a Windows path, and no tools Git Bash lacks (it has `curl`, `tar`, `sha256sum` and `cut`). A self-hosted Windows runner without Git for Windows fails at the install step, with a
message that names it.

**The release.** `release.yml` builds two more targets: `x86_64-pc-windows-msvc` on `windows-latest` and
`aarch64-pc-windows-msvc` on `windows-11-arm`, each a `.tar.gz` of `cigen.exe` and the two provider plugins, with its
`.sha256`, so the install step stays one script (Git Bash's `tar` reads `.tar.gz`). On Windows, protoc comes from its own release archive, pinned and checked (Linux and macOS install it with apt and brew). The archive check runs `install.sh` under Git Bash and generates a fixture,
as the other targets do.

**The install step and `install.sh`.** Both read `uname -s`: `MINGW*`, `MSYS*` and `CYGWIN*` are Windows, giving
`pc-windows-msvc`. On Windows the architecture comes from `uname -s`: one ending in `-ARM64` is Arm. `uname -m` and
`PROCESSOR_ARCHITECTURE` report the emulated x64 Git Bash there, not the machine (the x64 build would still run,
emulated, but slower). The binaries end in `.exe`, and `cigen generate` looks for its plugins
with the platform's executable suffix.

**False skips particular to Windows.** Passes are already scoped by `runner.os` (it's in the skip cache key), so a
Windows run never reuses a Linux pass. What's left is a Windows hash missing something the Windows build reads:

- **CRLF.** cigen hashes the files on disk, so with `core.autocrlf` on, a Windows hash covers the CRLF text the build
  reads. That's the right thing to hash, and it never matches Linux's, which only costs sharing. cigen must not
  normalize line endings: a hash of LF text would miss a `.gitattributes` change that changes what Windows builds. A
  test hashes a CRLF checkout and checks that changing `.gitattributes` `eol` changes the hash
  (`tests/windows_runners.rs`, #302). cigen now hashes a file by its git object ID with the settings that decide its
  checkout bytes (`core.autocrlf` among them), so the planner hashes a job on a GitHub-hosted Windows image with that
  image's settings and plans it (done: `HOSTED_WINDOWS_CHECKOUT`, probed on every hosted Windows image,
  [run](https://github.com/cigen-dev/windows-git-config-probe/actions/runs/48992116671)); other Windows runners check
  their own pass. mockci's checkout uses `core.autocrlf=true` on a `windows-*` runner, so a test catches a Windows job
  hashed with other settings. cigen's
  own `*.sh` files are LF on Windows checkouts too (`.gitattributes`), so `install.sh` runs under Git Bash there.
- **Path separators.** A `\` in an input glob escapes the next character, so a Windows path (`docs\guide`) would
  match nothing; cigen refuses a `\` that doesn't escape a glob metacharacter, a `\\`, and any glob with a `\` that
  matches no files (`pathspec::check_separators` and `check_matched`, at `validate` and when hashing). Git for Windows
  reads `\` in a pathspec as a separator, so escapes reach git as classes (`\[` as `[[]`, `pathspec::git_glob`).
  `git ls-files` gives `/`, but `walkdir` (outside git, and inside a directory a link reaches)
  gives `\` on Windows. A path compared with a glob or put into a digest is made `/` first, so the same file matches
  the same globs and hashes the same whichever way it was listed. A glob that silently matches nothing there would be a
  false skip.
- **Case.** Windows paths are case-insensitive and Git for Windows sets `core.ignorecase`, but glob matching stays
  case-sensitive, as on Linux, so both hash the same file list. The false skip it leaves is a build that names a file
  in another case than git's (`include_str!("README.MD")` for `README.md`): an explicit input in the build's spelling
  matches nothing, and cigen doesn't report that (`cigen explain` shows "(no files)"). Two tracked paths that differ
  only in case can't both be checked out on Windows; cigen doesn't warn about them yet.
- **Symlinks.** With symlinks enabled, a tracked link checks out as a link, and cigen hashes it as on Linux (its text,
  where it resolves and what it reaches). A runner that can't make links checks it out as a file holding the link's
  text, which is also what the build reads there, so hashing the file's content stays right. Directory links and
  junctions need `read_link` tests on a real runner.

**Testing without a Windows machine, and with one.**

- **mockci** models a Windows runner on Linux: a `windows-*` label sets `runner.os` and `RUNNER_OS` to `Windows`, a
  step with `shell: bash` runs in bash on the host, and a run step with no `shell:` is PowerShell, which mockci refuses
  to run, failing the job. A generated step missing `shell: bash` fails the existing skip scenarios when they run on a
  `windows-latest` job. The install step is tested with a stub `uname` (`MINGW64_NT-10.0-26100`, and `MINGW64_NT-10.0-26200-ARM64` with `-m` still `x86_64`), against a local release directory through `CIGEN_RELEASE_URL`.
- **cigen's own CI** gets a `windows-latest` job: `cargo test` for the hashing, path and glob tests, then a smoke
  script under Git Bash. It builds `cigen.exe`, packages it as a release archive in a local directory, and runs a
  fixture's generated install, hash and record scripts twice: the second hash must equal the first, and after an input
  changes it must differ. That runs on a real runner, with real CRLF checkouts, real symlinks and real separators,
  which mockci can't fake. mockci itself stays Unix-only.

**CircleCI.** A CircleCI Windows job is hashed in the Linux setup job, which reads LF text, while the job reads CRLF.
Its skip would have to hash on the Windows machine, as GitHub's does. Not part of this.

**Order.** Small PRs, each test first:

1. Confirm the runner facts with a throwaway workflow run. Done: see "Confirmed on both images" above.
2. `shell: bash` on every generated step; the golden fixtures change, and mockci's Windows runner model lands with it. Done.
3. Paths made `/` before matching and hashing, with Windows unit tests, and the `windows-latest` CI job running them.
   Done.
4. The Windows release targets and `install.sh` (archive check under Git Bash). Done.
5. The generated install step for Windows, and the smoke script in the `windows-latest` job. Done: the smoke script is
   `tests/install_step_scripts.rs`, which runs the generated install and hash steps in bash (Git Bash on the `windows`
   job). The install step feeds the archive to `sha256sum` on stdin (given a path with `\` in it, such as
   `RUNNER_TEMP`'s `D:\a\_temp`, it puts a `\` before the hash) and extracts from inside its directory (GNU tar reads
   `D:\...` as a remote host). It installs from Git Bash and from MSYS2's and Cygwin's shells, and a checksum that isn't
   64 characters never matches.
6. The `windows` job stops waiting for `build_cigen` (it downloaded the Linux binary it never runs, about two minutes).
   Done: in `cigen_install: job` mode a job on another OS or architecture than the install job
   (`cigen::schema::can_run_build`, which replay shares), or on a runner cigen can't resolve, takes no cigen from it,
   and such a job with `inputs` is a generate error; when cigen can't tell the install job's platform, only Linux jobs
   may have `inputs`. It can skip once it has a Windows cigen to hash with: a Windows build in the install job, or the
   release install from 0.2.1, the first release with Windows builds. Then the planner leaves Windows jobs out (CRLF),
   replay counts Windows runs as skipping like any other (except a run that can't run the install job's build, and
   every Windows run when the cigen it models has no Windows release), and the docs lose their Windows caveats. Done.
   The case studies and the 0.2.1 post are marketing's to rerun, after the 0.2.1 version bump.

### Splitting a mixed-OS GitHub matrix

A job that runs GitHub's own matrix on more than one OS shares one pass, so every entry gets a runner on each push,
even the entries whose OS could skip. The jobs it needs then run too. Replayed over the last 100 commits of pydantic's
port (with `cigen_gate` as its check), the split skips its two mixed-OS matrices in the plan on 36 commits. That avoids
288 entry starts, plus 1,008 starts of the 28 PGO wheel builds the entries need. Replay knows the durations of 14 of
those builds, which come to 2,858 runner minutes; the other 792 starts have no duration. The same figures
come from a replay of the port in three workflows that GitHub would run (the largest is 476,751 bytes, after #781), of
the 99 commits up to the same one (15 December 2026): 2,136 of 11,187 runs skip with the split and 1,128 without
(`docs/src/content/case-studies/pydantic.md`, a draft). Done: the loader splits a literal mixed-OS matrix under the
planner into a cigen `matrix:`, a job per entry (`config::split_matrix`). Each keeps the check name GitHub gave its
entry (`schema::named_entries`, probed on GitHub), and the jobs that need it need every part. It leaves whole a job
with `outputs:`, one a dependent reads through `needs` in an expression, and a matrix from an expression, and
`mixed_os_matrix` warns with the reason. A matrix on one OS whose runner reads `matrix` could be split the same way;
not yet, since no replay has shown one worth it. Skipping each entry in its own job instead saves nothing (each still starts a runner), and a matrix the planner
filters (`fromJSON` of the entries to run) leaves a required check per entry waiting forever.

## Pipeline values on CircleCI

Built (PR "pipeline values core" #130 and the CircleCI provider PR #137); verification against real CircleCI pending
(sc-8527). Before it, a CircleCI job that used a pipeline value (`<< pipeline.parameters.suite >>`,
`<< pipeline.git.branch >>`) anywhere in its definition always ran, and so did every job that needed one. CircleCI fills the value
in when it compiles the config, so the files and config a job's hash covers are the same whatever the value, and a pass
with one value would skip a run with another. A project with a `suite` or `deploy_env` parameter loses skipping on most
of its jobs.

**Proposal.** Hash the values themselves. Each value a job uses becomes part of that job's identity, as a cigen
`matrix:` entry already is (#117): the same plumbing carries both.

**Which values a job uses.** The scanner looks at what the provider actually generates for the job, not a list of keys:
the job's mapping as written to `main.yml` (image and service tags, `environment`, `working_directory`, `parallelism`,
`resource_class`, every step and its `when`/`unless` conditions, orb command parameters), its entry in the workflow
(`context`, `serial-group`), the checkout command, and every command it reaches, transitively. Each
`<< pipeline.NAME >>` it finds names one value. Anything the scanner can't read as a plain name (a tag it can't parse,
a name it doesn't know) keeps the job always running, as today. Two cases stay always-running on purpose:

- `pipeline.id` and `pipeline.number`, which differ in every pipeline: a hash containing them never matches, so the job
  would run anyway and save a pass nobody looks up.
- A step from an orb (`node/install`): the orb's own commands aren't in the generated config, so whether they use a
  pipeline value can't be seen, and by Principle 3 ("never skip on doubt") a job that can't be shown to be safe runs.
  Before this, such a job skipped like any other, a latent false skip (STATUS known problem 35). An orb can opt back into skipping with
  `circleci: { orbs_without_pipeline_values: [node] }`, which says its commands read no pipeline values. Each orb named
  there must be pinned to an exact version in `orbs:` (`circleci/node@5.2.0`, not `@5` or `@volatile`), or generate
  fails, since a moving version could start reading one; the pinned reference goes into the hash of every job that uses
  the orb, so moving the pin reruns them.

**A dependent's values.** A job's hash covers the whole hashes of the jobs it needs. So each job's values are mixed into
its own digest, inside the hasher's one per-job computation (`JobHasher::compute`), whether it's hashed as the job
being run or as a need of another. A dependent's hash then changes when its need's value does, through the composition
it already has, and the setup job's plan and the job agree by construction, since both run that same code. For that,
`cigen hash` needs the values of the job's needs too: the hash step passes `--uses-pipeline-value JOB=NAME` for the job
and every job it needs, transitively, and a `--pipeline-value NAME=VALUE` for each value those use. A use naming a job
the config doesn't have is an error, since ignoring it would hash that job without its value. The tests assert that a dependent reruns when only its need's value changes.

**Getting the value to `cigen hash` unchanged.** The value never passes through `environment:`, where CircleCI sets an
empty value to `<nil>` (so `""` and a literal `<nil>` would hash alike), and never sits inside a shell string. The step
that hashes (the job's own hash step, a recorder's, and the setup job's `Hash jobs` step) reads each value from a quoted
heredoc, as the setup job's parameters step does (#125), and passes it as one argument. The heredoc ends with a line
holding `<< pipeline.id >>`, made when the pipeline is triggered, so a value can't end it early and run the rest as
shell:

```sh
# generated: the hash step's command (fragment)
v0=$(cat \<<'CIGEN_PARAMETER_VALUE_END_<< pipeline.id >>'
<< pipeline.parameters.suite >>
CIGEN_PARAMETER_VALUE_END_<< pipeline.id >>
printf .)
v0=${v0%.}
v0=${v0%?}
cigen hash --job test --pipeline-value "pipeline.parameters.suite=$v0" \
  --uses-pipeline-value build=pipeline.parameters.suite ...
```

`cigen hash`, `cigen plan` and `cigen explain` take `--pipeline-value NAME=VALUE` (the first `=` ends the name; the value
is the rest, whatever it holds) and `--uses-pipeline-value JOB=NAME` (by config id; built in the core, PR "pipeline
values core"). A value a job uses that no `--pipeline-value` gives is an error for that job: `cigen hash` fails, so the
job runs as any job that can't hash does, and `cigen plan` counts the job, and every job that needs it, as unhashable and
keeps it, so the setup job never skips on a value it couldn't read. An empty value is a value, unlike none at all. The
values go into the job's digest as their own section (`\0pipeline\0`, then each name and its length-prefixed value,
sorted by name), and the matrix entry is mixed in on top, so no matrix entry can collide with a pipeline value.

**The value's exact text** doesn't have to be predicted, only equal in both places. The setup job and the job see the
value compiled by CircleCI from the same text, so a boolean is `true` in both, a parameter left unset is its default in
both, and spaces, quotes and newlines reach both heredocs alike. What could break that equality is the continuation,
which passes the parameters on to the continued pipeline: #125 writes their JSON with `jq` from the same heredocs, so
each value arrives unchanged (before it, a value holding `"` or a newline stopped the pipeline continuing, and a
backslash could arrive changed).

**`pipeline.git.branch`** is hashed like any other value. Pass keys are scoped by branch, but a branch also looks up
`main`'s passes, and a job that uses the branch name may behave differently there.

**Not yet verified against CircleCI:** whether CircleCI substitutes a value into a YAML string after parsing (as mockci
does), so a value holding `"` or `:` stays inside the string, or into the text before parsing, where such a value would
fail to compile (loudly, never a silent skip). This goes on the throwaway-project checklist with the scheduled-pipeline
check (sc-8527).

**Test first**, in mockci's CircleCI mode:

- A job using a parameter skips when the value is the same and reruns when it changes (a string, a boolean, an integer,
  an empty string, a value left at its default and then given explicitly as the same text).
- Values with spaces, quotes, a backslash and a newline skip on a rerun with the same value and rerun with another.
- One test for each place a value can appear (an image tag, `environment`, `working_directory`, `parallelism`, a
  `when` step's condition, an orb command's parameter, a command the job reaches through another command), and one
  showing that a tag the scanner can't read keeps the job always running.
- A dependent reruns when only its need's value changes, and skips when neither changed.
- A job using an orb step always runs; with the orb in `orbs_without_pipeline_values` and pinned, it skips, and moving
  the pin reruns it. An unpinned orb in that list is a generate error.
- An unset value variable makes the job run, in the job's own hash step and in the setup job's plan.
- A job using `pipeline.git.branch` that passed on `main` runs on a feature branch, which looks up `main`'s pass.
- `pipeline.number` keeps the job always running.

## Hardening the generated workflows (after 0.2.1)

zizmor, run on cigen's own generated workflows, finds what every user's generated workflows have too: actions named
by a moving tag (`actions/checkout@v4`), checkouts that leave the job's token in `.git/config`, jobs with no
`permissions:`, and images named by a moving tag. Modules already pin their actions to commits (`src/modules/steps.rs`
and each module's constants); the provider's own steps don't. Each change below rewrites every golden file, so each is
its own PR after 0.2.1, and zizmor joins the `lint` job with an ignore list that shrinks as each one lands.

### Actions pinned to commits

Built (#32 part 1; STATUS.md has the details): one table, `src/actions/action.yml`, pins every action cigen writes,
Dependabot keeps it current with a 7-day cooldown, a fixture test refuses an unpinned one, and each job's hash covers
the pins its steps use. Also built (#305): on GitHub Actions `cigen hash` and `cigen plan` check that the checkout left
`$GITHUB_SHA` with no tracked file changed or hidden from git, and run the job (or plan none) when it didn't
(`src/checkout_guard.rs`). Planned (#32 part 2): a config that pins or replaces an entry
(`github: { actions: { <role>: owner/repo@ref } }`), with the ref in the hash of each job that uses it (a tag or branch
resolved like a user's `uses:`), and, with a replaced cache restore, a skip step that checks the restored marker holds
the job's hash ([design](https://github.com/DocSpring/cigen/issues/32#issuecomment-7465345289)).

### Checkouts that don't keep the token

- The checkouts cigen writes set `persist-credentials: false`, so later steps (and anything they run) can't push with
  the job's token from `.git/config`.
- A job that pushes turns it back on through its existing checkout options (`checkout: { persist-credentials: true }`),
  which cigen passes through. This depends on how providers' PR #179 classifies checkout options: a
  `persist-credentials` the user sets is the user's, and the default cigen adds is cigen's.

### Least privilege, for cigen's own jobs only

- cigen's own jobs (the planner, the gate, the install job, the steps the skip cache needs) get exactly the
  permissions they use: `contents: read`, `actions: read` with an install job, `actions: write` where the GitHub cache
  saves a pass, `id-token: write` for a pass store that checks the run's OIDC token. `store_permissions` already does
  this for the planner and the gate.
- A user's job is never changed silently. A job with no `permissions:` inherits the repository's default, and adding a
  block takes away every permission it doesn't list, which would break deploys, release uploads and pull request
  comments. cigen passes the user's `permissions:` through as written. Least privilege for users' jobs comes only as an
  opt-in setting (or a warning on a job with no block), never as a default.

### Images pinned by digest where cigen picks them

- An image cigen chooses itself (CircleCI's setup job runs `cimg/base:<tag>`) is pinned by digest, in the same table,
  kept current the same way.
- A user's own images stay as written. Their digests are already hashed into the job's key (PR #163), so a moved tag
  reruns the job; pinning them is the user's choice, which zizmor on their side reports.

## Local clone: later

- **CircleCI machine runners.** `local_clone:` is GitHub only. CircleCI's self-hosted machine runners keep their disk
  too, and the built-in `checkout` step could borrow a mirror the same way: a step before it to update the mirror and
  link the workspace, and Verify after it against `$CIRCLE_SHA1`.
- **A lock on macOS.** macOS has no `flock`, so Prepare always skips there. A lock built on `mkdir` (atomic on every
  filesystem), with the holder's pid in it and a stale lock taken over after the timeout, or `shlock`, would let macOS
  runners use the mirror.

## Runner speedups on CircleCI

`runner_speedups:` is GitHub only. A CircleCI `machine` executor is a throwaway VM with passwordless `sudo` too, so the
same script could run as a job's first step there. Before building it, measure each setting on CircleCI's Linux
machine images: its disks aren't Azure's, so `nodiscard` may save nothing, and its Docker may not use overlay2. A
`docker` executor runs steps in a container and gets none, as a GitHub `container:` job does. The step would go before
CircleCI's `checkout`, gated on the executor being `machine`, and a remote Docker (`setup_remote_docker`) isn't the
VM's own Docker, so the restart wouldn't reach it.

## Order of work

Done or nearly done (December 2026): the clean-up, the mock CI harness, one schema in two layouts, derived inputs and
the first modules, the GitHub planner, the agent tools, cigen's own CI, CircleCI parity for skipping.

Next, in this order of weight (the pillars in "What cigen is"):

1. **DocSpring's own CI generated by cigen.** Convert DocSpring's CircleCI pipeline to a `.cigen/` config in the
   DocSpring repository (privately, on a branch there), close each gap in cigen with a general feature here, and keep
   going until cigen's output can replace the hand-written generator. The gap list lives in the DocSpring repository,
   never here. The switch happens once cigen covers everything the generator does, with no period of shadow runs
   beside it (see "DocSpring").
2. **Other complex projects.** Convert large public projects' CI (monorepos, matrices, several languages) and measure
   the config saved, alongside the minutes. A module that's missing (Python, #310) comes before more skipping work.
3. **Restoring a skipped producer's outputs**: the largest cap on skipping after Windows. Built on GitHub's cache
   (STATUS.md known problem 17 has its limits), with Windows and macOS consumers too (#861), and counted by
   `cigen replay` and the local `cigen plan`, and on CircleCI (STATUS.md known problem 17). See "Restoring a skipped
   producer's outputs" for the design.
4. **Fast defaults.** Efficient checkouts for every generated job (done: STATUS "Checkouts"); the self-hosted runner
   local clone (done: STATUS "Local clone", and [the guide](../docs/src/content/docs/local-clone.md)); module caches
   reviewed against current best practice (reviewed in [MODULE_CACHES.md](MODULE_CACHES.md): the rust module's CircleCI
   cache pruned, the playwright browser cache measured and kept; open: measuring it on CircleCI).
5. **`cigen analyze`**, the best-practices linter: the community rule set (detections and the changes an agent
   applies, as data, with a contribution guide), JSON output an agent acts on, and a scheduled CI job that updates
   cigen and reports new suggestions.
6. **Skipping correctness** stays a standing rule, not a roadmap item: every hash or skip change needs a test that
   changes an input and asserts the job runs.

## Provider-neutral triggers (#36)

A workflow's `triggers:` (`pushes`, `tags`, `pull_requests`, `schedules`, `manual`) renders for each provider. Built:
GitHub's filter patterns as one matcher (`crates/filterpattern`, shared with mockci and replay); the GitHub rendering,
as the workflow's `on:`; and on CircleCI, `pushes`, `pull_requests` (any branch, with base branches a warning),
`manual` (`run_<workflow>`) and `schedules` (by `scheduled_pipeline_signal`) as the continued workflow's `when:`. To
check on real CircleCI: that a continued config whose every workflow's `when` is false is accepted (a push to a branch
no workflow takes), that `matches` takes the `(?s:...)` groups, and what a schedule name with a quote in it does to a
`when` that compares `<< pipeline.schedule.name >>` (CircleCI pastes the name in raw; a config that no longer parses
fails the pipeline, which runs nothing rather than skipping). CircleCI `tags` are built too: the legacy tag filter on
every job of a workflow with `tags` and on the setup job, `matches` on `<< pipeline.git.tag >>`, and a tag pipeline
that never skips and never records. A scope of its own (`tag:<name>:`) would be safe but almost never reused, since a
tag is pushed once, and a branch's pass says nothing about a release. To check on real CircleCI as well: that the
setup job runs for a tag with the filter, and that a tag no workflow takes (the setup job's filter takes every tag)
meets the continuation check above. And, in a GitHub App project as well as an OAuth one, what an empty pipeline value
is. CircleCI's docs disagree: the pipeline values table says `<< pipeline.git.tag >>` is empty on a branch, but the
expressions reference says a value with nothing in it is undefined, and equal to nothing, outside GitHub OAuth
projects. If it's undefined there, `equal: ['', << pipeline.git.tag >>]` is false on every branch, so a workflow with
both `tags` and `pushes` or `pull_requests` never runs on a branch, and its gate never reports (a broken pipeline, not
a false skip). The same goes for `<< pipeline.git.branch >>` in a tag pipeline, which every other workflow's
`matches` reads. mockci models only the OAuth reading. Check a branch push to a workflow with `tags` and `pushes`, and
a tag push beside a workflow with `pushes` only.

## Not building

Runners or compute (cigen configures self-hosted runners' checkouts, but doesn't run machines), a cache service of our
own (modules configure existing caches, and a skipped producer's outputs go in the provider's own cache), test selection inside a job, test analytics, flaky-test tracking, merge
queues, local CI runners, or a CI platform of our own.

## DocSpring

cigen began as an attempt to extract and open source DocSpring's Ruby CircleCI generator, which already does
content-hash skipping in a setup workflow, automatic job fingerprints, skip reports and contract tests. That generator
is the design reference for cigen's skipping. Generating DocSpring's own pipeline is now the first goal (see "Order of
work"), so everything must fit the model: CircleCI setup workflows and continuations, generation-time
conditions, approval jobs, multi-architecture jobs, self-hosted runner routing and per-job contexts must all fit the
model. DocSpring's configuration is private: describe ideas from it, never copy its code or config into this repo.

The plan (agreed 10 December 2026). Earlier attempts stalled because the generator decides much of its pipeline when
the pipeline starts (commit message flags, which runners have room, probes of other systems), while cigen writes its
config ahead of time, so each such need turned into another one-off key. cigen gains two extension points, beside the
simple keys, which stay:

- **At generate time, project code in `.cigen/`** written in Starlark (deterministic and hermetic by design): functions
  and loops that build jobs, a project's own modules, and a pass over the whole job graph before it's written. Its
  output is ordinary config, hashed like any other, and the drift check catches committed output that's stale.
- **At pipeline time, facts**: named values the setup job computes. A fact may choose which jobs run, or pick one of a
  job's variants, each generated ahead of time and hashed. It never skips a job on its own or writes config.

`flags:` and `run_if_flag` stay as the simple option, with facts and Starlark the option for projects that need more:
more than one way to do it, from the simple to the custom. For steps the strict reader refuses, the plan is that a
project may opt out of strict reading (a planned setting) and rely on its declared inputs plus the files its scripts
load (#631). The switch is one step: when cigen's output does everything the generator does, it replaces the
generator.

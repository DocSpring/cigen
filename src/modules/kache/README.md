# `kache` module

Caches the job's Rust compiles with [kache](https://github.com/kunobi-ninja/kache), a content-addressed build cache
that wraps `rustc`. List it after the `rust` module, whose toolchain it wraps.

```yaml
jobs:
  test:
    modules:
      - rust
      - kache
    inputs: ['src/**']
    steps:
      - run: cargo test
```

## Parameters

| Parameter           | Default                                                       | Meaning                                                                                                                                                                                                                             |
| ------------------- | ------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `version`           | the release the module pins (`2.5.0`)                         | a kache release, such as `2.5.0`                                                                                                                                                                                                    |
| `save_branch`       | the repository's default branch on GitHub, `main` on CircleCI | the only branch that saves the kache store; other branches read it                                                                                                                                                                  |
| `remote`            | none: the store is kept in the CI provider's cache            | an S3-compatible bucket kache shares compiles through: `bucket`, and optionally `region` (`us-east-1`), `endpoint` (`https://` only), `prefix` (`artifacts`) and the key secrets' names; see [the remote](#an-s3-compatible-remote) |
| `write_environment` | `kache-write`, when `remote` is set                           | GitHub: the environment holding the remote's write keys, named only on a push to `save_branch`; `null` names none                                                                                                                   |
| `manifest_key`      | none: kache-action's own                                      | GitHub, with `remote`: kache-action's `manifest-key`, the name of the list of what the job compiled, which the next run prefetches; it also turns on sharded prefetch and upload                                                    |

The module installs the release it pins, never "latest", so a job runs the same kache on every commit. A new cigen
version may pin a newer release, and `version:` picks another one.

## What it adds to a job

Both providers set `KACHE_ADAPTIVE_INCREMENTAL=0` for the job's steps: the rust module caches `target/`, and kache
neither stores nor uploads crates it compiles incrementally.

- **GitHub Actions**: `kunobi-ninja/kache-action` with `version` set, the store in the Actions cache (`github-cache`)
  under the job's own key prefix (`cache-key-prefix: kache-<job>`), and `pr-comment: false` (so the job needs no
  `pull-requests: write`). `save-cache` is true only on a `push`, `workflow_dispatch` or `schedule` run of `save_branch`
  (unset, the repository's default branch, `github.event.repository.default_branch`), or the `closed` run of a pull
  request merged into it. Open pull requests and merge groups never save, since their refs aren't
  `refs/heads/<save_branch>`, and `pull_request_target`, `issue_comment` and `workflow_run` run on the default branch's
  ref but can build a pull request's code, so they never save either. The step has `continue-on-error: true`. When it
  fails, the next step clears `RUSTC_WRAPPER`, which the action exports as soon as kache is unpacked, so the job
  compiles without kache instead of failing to find it.
- **CircleCI**: `restore_cache` of `~/.cache/kache` from `save_branch`'s newest save, then a run step that downloads the
  release archive for the runner (Linux or macOS, x86_64 or arm64), checks it, puts `kache` and
  `kache-engine` in `~/.local/bin` and only then sets `RUSTC_WRAPPER`. If any of that fails, the step warns and Cargo
  compiles without kache. After the job's steps, `kache daemon stop`, then `save_cache` under a key with the job, the
  branch and the revision. On every branch but `save_branch` the store is emptied before the save, and only
  `save_branch`'s keys are restored, so nothing another branch's generated config compiled reaches its builds. That holds
  only for configs cigen generated: CircleCI's cache is shared by every branch, and a branch whose config saves under
  `save_branch`'s key isn't stopped (STATUS known problem 28). The branch comes from `$CIRCLE_BRANCH` in the shell, not a
  pipeline value. CircleCI has no value for the default branch, so unset, `save_branch` is `main` there: in a
  repository whose default branch is another, set it, or no branch saves a store that's restored.

Each job keeps its own store (its name is in the key), because a cache key is written once: jobs sharing one would keep
only the first job's store.

The CircleCI download is checked against SHA-256 checksums the module pins for its default version, so it proves the
archive is the one the module was written against. With another `version:`, the module can only check the `.sha256`
from the same release, which proves the download is complete but not where it came from.

## An S3-compatible remote

With `remote`, kache also reads and writes compiles in a bucket (AWS S3, Cloudflare R2, MinIO, or another S3-compatible
store), so jobs and branches share them. Nothing in `remote` is secret: the keys come from the CI provider's secrets,
named as kache names them, `KACHE_S3_ACCESS_KEY` and `KACHE_S3_SECRET_KEY`.

```yaml
jobs:
  test:
    modules:
      - rust
      - kache:
          remote:
            bucket: build-cache
            region: auto
            endpoint: https://<account>.r2.cloudflarestorage.com
    inputs: ['src/**']
    steps:
      - run: cargo test
```

Whoever can write the bucket decides what every build restores, and a poisoned cache is a false green. So only
`save_branch` writes, and the bucket's policy is what enforces it: give the writing keys `s3:GetObject` and
`s3:PutObject`, and every other key `s3:GetObject` only.

- **GitHub Actions**: kache-action gets the `s3-*` inputs and the two secrets. Store **read-only** keys as repository
  secrets, and **write** keys under the same names in an environment (`kache-write`, or `write_environment`) whose
  deployment branches are `save_branch` only. The job names that environment only on a push to `save_branch`, so its
  secrets replace the repository's there and nowhere else. A pull request, another branch, a schedule, and
  `pull_request_target` and `workflow_run` (which run on the default branch's ref with its secrets, but can build a pull
  request's code) all get the read-only keys, and `save-cache` is false for them, which also turns S3 uploads off. The
  environment is named with `deployment: false`, so it creates no deployments; a name that comes to `''` names none, so
  its branch rules never stop another run. kache itself writes only on a push to a protected branch, so protect
  `save_branch` (branch protection or a ruleset). With a remote, the module sets `github-cache: false`: kache-action
  reads an empty bucket (a secret's on a fork's pull request, an unset variable's anywhere) as no remote, and would
  otherwise fall back to one Actions cache key that every job shares. A fork's pull request gets no secrets at all,
  so kache warns and compiles cold. With `write_environment: null` the job names no environment and the
  repository's keys are used everywhere: if they're read-only, every push to `save_branch` still tries to upload and
  warns when the bucket refuses, which costs nothing else. The module sets the job's `environment`, so a job whose
  `github:` sets one is refused.
- **CircleCI**: once kache installs, the job writes the remote to `~/.config/cigen/kache.toml` and points
  `KACHE_CONFIG` at it (the kache daemon doesn't read `KACHE_S3_*`), outside the store so no cache saves it. On every
  branch but `save_branch` the file sets `remote_readonly` and the job sets `KACHE_REMOTE_READONLY=1`. The keys come from
  the job's environment (project variables or a context), and **on CircleCI the bucket's policy is the only boundary**:
  cigen attaches a job's contexts to every run of it, and a context restricted to `save_branch` fails every other
  branch's workflow as unauthorized, so the keys a job gets are every branch's keys. A branch that edits its own config
  can drop the read-only setting (STATUS known problem 28). Give CircleCI read-only keys if only `save_branch` may write
  (another writer, such as the GitHub side, fills the bucket), or accept that any branch can write.

On GitHub, `bucket`, `region`, `endpoint` and `prefix` may each be a repository variable or secret, written exactly as
`${{ vars.NAME }}` or `${{ secrets.NAME }}`, and passed to kache-action as written. A longer expression is refused.
cigen can't check that an endpoint from a variable is `https://`, but kache refuses plain HTTP itself.
`access_key_secret` and `secret_key_secret` name the secrets holding the keys, when they aren't `KACHE_S3_ACCESS_KEY`
and `KACHE_S3_SECRET_KEY`: the same names in the repository's secrets (read-only) and the write environment's
(read-write).
`write_access_key_secret` and `write_secret_key_secret`, set together, name the write keys' secrets when they're stored
under names of their own, such as `KACHE_RW_ACCESS_KEY_ID` beside a read-only `KACHE_RO_ACCESS_KEY_ID`. Each key is
then one expression, `${{ secrets.KACHE_RW_ACCESS_KEY_ID || secrets.KACHE_RO_ACCESS_KEY_ID }}`: only the job that names
the write environment has the write secret, so every other run gets the read-only key. Store the write secrets **only**
in the write environment, never as repository secrets, or every ref gets write access. A write name equal to its read
name, or one set with `write_environment: null`, is an error.
`manifest_key` (with `remote`) sets kache-action's `manifest-key`, the name of the list of what the job compiled,
which the next run prefetches. It also turns on kache-action's sharded prefetch and upload. Give each kind of build
its own key (clippy, test, release), as kache-action advises. On CircleCI, all of these are errors: write the values
out, and leave out `manifest_key`.

```yaml
# fragment
- kache:
    remote:
      bucket: ${{ vars.KACHE_BUCKET }}
      endpoint: ${{ vars.KACHE_ENDPOINT }}
      region: auto
      access_key_secret: KACHE_RO_ACCESS_KEY_ID
      secret_key_secret: KACHE_RO_SECRET_ACCESS_KEY
      write_access_key_secret: KACHE_RW_ACCESS_KEY_ID
      write_secret_key_secret: KACHE_RW_SECRET_ACCESS_KEY
    manifest_key: rust-test
```

The remote is part of the job's hash, so changing the bucket, region, endpoint, prefix, secret names, manifest key or
environment reruns the job. For a value from a variable, the hash covers the expression, not the variable's value:
changing the variable reruns nothing, which is safe, since the remote is never read to decide a skip.

## A cache never decides a skip

`cigen hash` decides whether the job runs before kache is installed, and the store is never an input, so nothing in it
can make a job skip. A miss, an empty store or a failed setup only costs compile time. A kache that installed but then
fails a compile fails the job.

## Inputs

kache reads the nearest `.kache.toml`, so every tracked `.kache.toml` is an input. The pinned version and action commit
are in the steps the module adds, which are in the hash too, so a new version reruns every job that uses the module.

## Not yet

- On GitHub Actions, kache-action keys the store by its prefix, kache's version, the platform and a hash of
  `Cargo.lock`, and a cache key is written once. So `save_branch` saves a job's store once per `Cargo.lock`: later runs
  restore that store, and what they compile isn't saved until `Cargo.lock` changes. The store gets staler, which costs
  compile time, never a wrong result. CircleCI saves under the revision, so it refreshes on every `save_branch` build.
- Remote stores other than S3-compatible ones (GCS, OCI), C and C++ compiles, and Windows runners.

## Under a merge queue

(unreleased, on main) `kache` tests the branch and the event only to decide whether to save its cache, so with
`skip: planner` under a merge queue a job that uses it still skips on `main` after its merge group passed
([`main` after the queue](https://cigen.dev/docs/skipping/#main-after-the-queue)). Its cache isn't refreshed on that
run; the next run of the job on `main` refreshes it.

## Pinned actions

| Action                      | Release | Commit                                     |
| --------------------------- | ------- | ------------------------------------------ |
| `kunobi-ninja/kache-action` | v1      | `061011817fd04b0e460f79d6bb3c115b1fc8f029` |

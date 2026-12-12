# Module caches against current practice

A review of every module that caches (December 2026), against each tool's own docs. Two questions for each:

1. **Can a restored cache change the job's result?** Caches are transparent to skipping: a job's hash never covers
   what a cache restores, so a cache may change how fast a job runs, never what it does. A restore key that falls back
   to an older cache must not let a stale build artefact (a `target/`, a `node_modules`, installed packages) stand in
   for the one the commit would build. A finding here is a correctness bug.
2. **Does it cache what the tool's docs say to cache, and no more?** A finding here costs time or cache space.

## Summary

| Module       | Restored cache can change the result?                                      | Against the tool's docs                                                          |
| ------------ | -------------------------------------------------------------------------- | -------------------------------------------------------------------------------- |
| `go`         | No: Go's caches are content-addressed, and earlier test results expire     | Matches setup-go, with a stricter key                                            |
| `kache`      | No: content-addressed compiles, and only `save_branch` writes              | Matches kache-action                                                             |
| `node`       | No: only the package manager's downloads, and a frozen install always runs | Matches setup-node                                                               |
| `playwright` | No: browsers keyed by Playwright's version, and apt checks every `.deb`    | Playwright's docs advise against caching browsers: measure (finding 2)           |
| `python`     | No: downloads and wheels built from source, and the install always runs    | Matches uv's CI guidance (`uv cache prune --ci`)                                 |
| `ruby`       | No: Bundler loads only the locked gems, and the key names Ruby and the OS  | Falls back to an older cache where setup-ruby rebuilds; `bundle clean` bounds it |
| `rust`       | No on GitHub. On CircleCI, safe only through cargo's mtime checks          | CircleCI caches too much and never prunes `target/` (finding 1)                  |

No module restores a cache that can change a job's result. Two findings cost time, and one is safe only because of how
cargo checks freshness, so it's worth closing too.

## Findings

### 1. rust on CircleCI: all of `~/.cargo` and all of `target/`, never pruned

The CircleCI path saves `~/.cargo/registry`, `~/.cargo/git` and `<path>/target`, keyed by the architecture, the
toolchain and `Cargo.lock`, falling back to the newest cache for the same toolchain (`src/modules/rust/README.md`).

- **Twice the sources.** The Cargo book says caching the whole Cargo home "will contain downloaded sources twice"
  (each crate's `.crate` in `registry/cache` and its extracted files in `registry/src`), and that it "should be
  sufficient to cache" `.crates.toml`, `.crates2.json`, `bin/`, `registry/index/`, `registry/cache/` and `git/db/`
  ([Cargo home](https://doc.rust-lang.org/cargo/guide/cargo-home.html#caching-the-cargo-home-in-ci)). `registry/src`
  and `git/checkouts` are rebuilt from those on the next build.
- **A `target/` that only grows.** A miss restores the newest cache for the toolchain, the job builds over it, and the
  save holds both the old and the new artefacts. A toolchain file that names a channel (`stable`) keeps one key while
  rustc moves on, so every rustc's artefacts pile up. Swatinem/rust-cache, which the GitHub path uses, cleans before it
  saves: "Dependencies that are no longer used", "Anything that is not a dependency", "Incremental build artifacts"
  and "Any build artifacts with an `mtime` older than one week". It also sets `CARGO_INCREMENTAL=0`, and "the
  workspace crates themselves are not cached" ([rust-cache](https://github.com/Swatinem/rust-cache)). The CircleCI
  path does none of these.
- **Correctness.** It's safe today, but only through cargo's fingerprints. They name the rustc and the features, so an
  artefact from another rustc or other features rebuilds. A workspace crate's artefact counts as fresh only when its
  sources are older than its dep-info file. The checkout gives every source the time of the checkout, which is later
  than any artefact a past run saved, so each workspace crate rebuilds. That rests on file times. Dropping the
  workspace crates' artefacts before the save, as rust-cache does, takes the question away.

The fix: save only the Cargo book's list from `~/.cargo`. Before the save, remove the workspace crates' and the
incremental artefacts from `target/`. Set `CARGO_INCREMENTAL=0` for the job's steps, as rust-cache does on GitHub. A
pruning step that only removes files can't make a build wrong.

### 2. playwright: browsers cached where Playwright's docs advise against it

Playwright's CI page says "Caching browser binaries is not recommended, since the amount of time it takes to restore
the cache is comparable to the time it takes to download the binaries", and that on Linux the operating system
dependencies "are not cacheable" ([Playwright CI](https://playwright.dev/docs/ci)). The module caches the browsers
keyed by Playwright's version, which is what that page says to do if you cache them anyway. It also caches the system
packages' `.deb` files, which the page doesn't cover: the README's reason is a slow apt mirror, not the browsers.

Nothing here is wrong, but the browser cache is a claim against the tool's own advice with no measurement behind it.
The fix: time `playwright install` against the cache restore on GitHub's `ubuntu-24.04` (x64 and arm64) and CircleCI,
alternating the order, as the runner speedups probe did. If the restore isn't faster, turn the browser cache off by
default and leave the `.deb` cache, which the apt mirror justifies.

### 3. ruby: a fallback where setup-ruby has none

setup-ruby's `bundler-cache` uses `vendor/bundle` and keys it by the lockfile's hash, saying of a generated lockfile
that its hash "is then used for caching, which is the only correct approach"; its README describes no fallback
([setup-ruby](https://github.com/ruby/setup-ruby)). The module falls back to the newest cache for the same Ruby, OS
release and groups, then runs `bundle install` and `bundle clean` before the save.

This is safe. Bundler loads only the gems the lockfile locks, so a restored gem the lockfile no longer names is never
loaded, and `bundle install` installs any it lacks. A native extension restored from an older cache was built for the
same Ruby and the same OS release, both in the key. `bundle clean` stops the cache from growing. The fallback saves
reinstalling every gem when one changes, so it stays. No fix.

## Modules that match

- **go** caches `GOMODCACHE` and `GOCACHE`, as setup-go caches "Go modules and build outputs", keyed by `go.sum` (and
  `go.work.sum` and each workspace module's) where setup-go hashes `go.mod` by default
  ([setup-go](https://github.com/actions/setup-go)). Go's module and build caches are content-addressed, so a fallback
  restore can't change what's built. The build cache also replays `go test` results, which could pass a test whose
  inputs Go doesn't track; `go clean -testcache` expires them unless `test_cache: true`.
- **kache** stores compiles by content, so a compile restored for other inputs is never used.
  `KACHE_ADAPTIVE_INCREMENTAL=0` stops it from caching incremental state, and only `save_branch` writes the store or
  the remote bucket.
- **node** caches the package manager's own cache, never `node_modules`, as setup-node does ("The action does not cache
  `node_modules`"), keyed by the lockfile ([setup-node](https://github.com/actions/setup-node)). The frozen install
  always runs, so a fallback only saves downloads.
- **python** caches uv's or pip's downloads and runs the install every time. With uv it runs `uv cache prune --ci`
  before the save, which "removes all pre-built wheels and unzipped source distributions from the cache, but retains
  any wheels that were built from source", as uv recommends "at the end of your continuous integration job"
  ([uv cache](https://docs.astral.sh/uv/concepts/cache/)).

## Checkouts

Efficient checkouts (DIRECTION's fast defaults) are already the default. On GitHub every checkout is `actions/checkout`
at its default depth of one commit, with `persist-credentials: false` (`plugins/provider-github/src/setup.rs`). On
CircleCI the built-in `checkout` step's `method` defaults to `blobless`
([configuration reference](https://circleci.com/docs/reference/configuration-reference/)). A sparse checkout per job
isn't a safe default: a job's `inputs` say what its hash covers, not every file its steps read, so a sparse job could
build without a file it needs. The planner's sparse checkout (`planner: { checkout: sparse }`) stays opt-in.

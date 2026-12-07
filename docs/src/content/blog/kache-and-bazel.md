---
title: Should I use kache and Bazel together?
description:
  For a Cargo workspace, usually neither Bazel nor both. What Bazel's caching buys a Rust build, what kache gives you
  without changing build systems, why the two don't stack, and what covers most of Bazel's CI wins instead.
published: 2026-12-05
draft: true
---

Someone asked us this about a team with a few Cargo workspaces and slow CI: should they move to Bazel, add
[kache](https://github.com/kunobi-ninja/kache), or do both? Our answer was to pick kache, skip Bazel unless the
repository looks very different from theirs, and never run the two together.

## Should a Cargo workspace move to Bazel?

Usually not. Bazel pays off in a large monorepo with several languages, where it caches every build and test action by
its inputs and can run actions on remote machines. There it saves hours a day.

For an ordinary Cargo workspace the cost is high. Every crate needs a `BUILD` file, and third-party crates need Bazel
rules generated from your Cargo manifests by rules_rust's crate_universe, which you repin when dependencies change.
Contributors and coding agents who know `cargo build` and `cargo test` now work through a second build system that fewer
of them know.

The speed isn't free either. A remote cache has to be kept healthy, and when it isn't, Bazel builds cold. In a public
Bazel monorepo we looked at, the remote cache's circuit breaker tripped about a minute into runs on `main`, so most of a
76-minute build ran without it: 1,388 remote cache hits out of 27,514 actions. The figures are from the project's public
CI logs.

## What kache does

kache is a compiler cache. Cargo runs it as `RUSTC_WRAPPER`, so it sits between Cargo and `rustc`. For each compile it
hashes what can change the output: the toolchain, the target, the source files rustc reports reading, the contents of
the dependencies it links, the crate's features, cfg values and flags, and the environment rustc reports
([cache keys](https://ninja.kunobi.com/docs/kache/how-it-works/cache-key)). When it has seen that key before, it
restores the stored output instead of compiling. Libraries are cached on Linux, macOS and Windows, and executables, test
binaries and build scripts by default on Linux and macOS. A compile it can't cache runs through unchanged.

So in CI, a crate whose inputs didn't change is restored rather than rebuilt, and only the crates that changed, and the
crates that depend on them, compile. That's the part of Bazel's remote cache a Rust build needs most, and you keep
Cargo.

What kache doesn't do:

- **Cache test results.** It caches the test binary's compile. The tests still run. Bazel, by default, reruns a test
  only when the test or its dependencies changed, when it failed, or when it's marked external.
- **Run builds on other machines.** kache can share its store between machines (S3-compatible storage, Google Cloud
  Storage, a shared filesystem or an OCI registry), but every compile it misses runs on the machine doing the build.
  Bazel's remote execution sends actions to a pool of workers.

## Should you run them together?

We wouldn't. Bazel already caches every `rustc` action it runs, by a hash of that action's declared inputs, and it needs
to control exactly how each action runs to keep builds reproducible. A second cache underneath would store the same
compiles twice, under keys Bazel can't see.

It also doesn't happen by accident. rules_rust calls `rustc` itself as a Bazel action; Cargo's `RUSTC_WRAPPER` appears
in rules_rust only in crate_universe's step that asks Cargo for the dependency tree. To put kache under Bazel you'd have
to replace the toolchain's `rustc` with it. Then every compile would read kache's store and talk to its background
service, inputs Bazel never sees, and Bazel's [sandboxing](https://bazel.build/docs/sandboxing) exists to keep actions
to the inputs they declare. Choose one.

## What to use instead in CI

For a Cargo workspace, three things together get most of what a team hopes Bazel will do for CI:

1. **Two modules set up the toolchain and kache.** A job lists `rust` and `kache` under `modules`, and cigen writes the
   steps: the `rust` module installs the toolchain the project pins and caches cargo's downloads, and the `kache` module
   wraps `rustc` with kache, so the jobs that run recompile only what changed. kache's store goes in the Actions cache
   on GitHub and CircleCI's cache on CircleCI, one per job, saved only from `main`
   ([the kache module](/docs/modules/#the-kache-module)).
2. **Split slow test suites into jobs per crate or area.** Each job lists the files it reads, so a change to one crate
   reruns only the jobs that read it. That's close to Bazel skipping an unchanged test target, at the granularity of a
   job rather than a test.
3. **cigen skips whole jobs whose inputs already passed.** It hashes everything a job reads, and a job whose hash passed
   before skips its steps. With `skip: planner`, the workflow decides first and a skipped job gets no runner at all
   ([the planner](/docs/skipping/#the-planner)). kache never decides a skip: `cigen hash` runs before kache is
   installed.

For a workspace with two crates:

```toml title="Cargo.toml"
[workspace]
members = ["crates/parser", "crates/server"]
resolver = "3"
```

```yaml
# cigen.yml
provider: github

workflows:
  ci:
    jobs:
      test-parser:
        modules:
          - rust
          - kache
        inputs: ['crates/parser/**']
        steps:
          - run: cargo test -p parser
      test-server:
        modules:
          - rust
          - kache
        inputs: ['crates/server/**', 'crates/parser/**']
        steps:
          - run: cargo test -p server
```

Here `test-server` lists the parser's files because the server crate depends on it. A change to `crates/server/` reruns
only `test-server`, and when it runs, kache restores the parser crate and every unchanged dependency. cigen also adds
inputs a job forgets: `Cargo.lock`, the toolchain file and the job's own definition
([derived inputs](/docs/inputs/#derived-inputs)).

This has limits. You list each job's inputs yourself, where Bazel works them out from its build graph. The kache module
doesn't support Windows runners yet, and its S3-compatible remote store is new (unreleased, on main). On GitHub, it
saves a job's store again only when `Cargo.lock` changes, so the store gets staler between dependency updates, which
costs compile time but never a wrong result.

## When Bazel does make sense

When the repository is a large mix of Rust, Go and TypeScript, builds take tens of minutes even with a warm cache, and
the team is ready to own the build: the `BUILD` files, the generated crate rules and a remote cache that someone
watches. At that size, caching every action and running them across many machines is worth the work. For a few Cargo
workspaces, it usually isn't.

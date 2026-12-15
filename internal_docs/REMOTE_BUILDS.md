# Builds on a remote box

cigen's `target/` folders grow to tens of GB, and `cargo test --workspace` wants more CPU than a laptop or a small
agents machine has to spare when several agents build at once. `scripts/on-dev` runs a build, test or lint on a remote
build box instead, and the commit hook uses it when the checkout has a `.dev-host`.

```sh
scripts/on-dev task ci                     # clippy and test there; lint (typos, actionlint) here
scripts/on-dev task test                   # also task clippy, task fmt-check
scripts/on-dev cargo test --test golden_fixtures
scripts/on-dev env CIGEN_UPDATE_GOLDEN=1 cargo test --test golden_fixtures
scripts/on-dev sh -c 'cargo test --lib modules::ruby; cargo test --test module_ruby'   # several filtered runs
scripts/on-dev fetch integration_tests     # copy paths back from the box after a refresh
scripts/on-dev sync                        # only copy the checkout to every box
scripts/on-dev clean                       # delete this checkout's copy and its target/ on every box
scripts/on-dev clean --merged              # delete every finished or gone worktree's copy on every box
```

One cargo test filter applies to every test binary it runs: `cargo test --lib modules::ruby --test module_ruby` runs no
integration test, since none matches `modules::ruby`. For several filtered runs, give them to one `sh -c`, as above,
so they share one slot and one copy.

## What it does

1. Takes a build slot with `fleetlayer lease run`: this machine's kind first, then any named box outside the pool, then
   the pool `.dev-host` names, or whichever of its boxes' kinds is free first. `cargo fmt`, `cargo check` and
   `cargo clippy` take a light slot (`<kind>-light`), since they don't link. The slot is released when the command ends,
   however it ends.
   A run of the whole workspace's tests (`task ci`, `task test`, or `cargo test` with no `-p`, `--test`, `--lib`,
   `--bin`, `--doc`, `--example` or `--bench`) first takes the `cigen-workspace-test` lease, which allows two at once
   across the fleet, and only then asks for the build slot, so it holds none while it waits. Without that kind (outside
   the fleet), it says so and goes straight on.
2. Copies the checkout (the one the current directory is in, a worktree included) to
   `/opt/code/cigen/checkouts/<machine>-<checkout>` on the box the slot is on, by content and without `.git`, leaving
   out what `.gitignore` lists. The copy's `target/` stays there, so later runs build incrementally.
3. Runs the command in the copy under `nice`, inside a `systemd-run --scope` with a memory limit and no swap, with
   `~/.cargo/bin` on `PATH`, eight build jobs and a temporary directory of its own (`TMPDIR`, with `RUNNER_TEMP`
   inside it, so the file-hash cache the generated hash step keeps under `$RUNNER_TEMP/cigen` isn't shared between
   checkouts). If the box has no `protoc`, `scripts/on-dev-protoc` installs a pinned, checksummed release under
   `/opt/code/cigen/tools` first.

`task` isn't needed on the box: `task ci`, `task test`, `task clippy` and `task fmt-check` are spelled out as their
cargo commands, and `task ci` runs `lint` on this machine before taking the slot.

## `.dev-host`

`.dev-host` is at the checkout's root and gitignored, because box names and lease kinds are private to whoever runs
the boxes. `$CIGEN_DEV_HOST` holds the same text and wins over the file. Each line names a box:

```text
# .dev-host
pool <lease pool>
<ssh host> <lease kind> [heavy memory] [light memory]
<ssh host> <lease kind>
```

- `<ssh host>` is a name `ssh` and `rsync` reach without a prompt (a `Host` in `~/.ssh/config`), or `local` for this
  machine. A local run copies the checkout to `~/.cache/cigen-on-dev/checkouts/<machine>-<checkout>`, so the
  worktree's own `target/` isn't shared and the copy's stays warm, and runs in a `systemd-run --user --scope` (no
  scope where there's no systemd, as on macOS). With no pool line, `local <kind>` beside the remote boxes' lines takes
  whichever is free first, this machine included.
- `<lease kind>` is the box's lease kind; its light kind is `<lease kind>-light`. A box with no light kind takes its
  light runs on its heavy kind.
- The memory limits default to `24G` for a heavy run and `8G` for a light one.
- The `pool` line is optional. With it, the run asks, in order, for the `local` lines' kinds, then every other
  line's kind that isn't one of the pool's members (a box of your own, such as `build-1 build-1`), then the pool:
  `fleetlayer lease run <local kind> --or <named kind> --or <pool>`. So this machine's slot comes first, then your
  named boxes, and only then a box the pool picks by its tiers. At most four kinds go before the pool, in the order
  of the lines, since `fleetlayer lease run` takes five. A light run asks for each kind's `-light` kind where there
  is one, and `<pool>-light`. Fleetlayer refuses a pool beside one of its own members, so a line whose kind is in
  the pool (or, for a light run, in the heavy pool) is left to the pool. When the pools can't be listed, only the
  `local` lines go before the pool. When the pool hands out a box no line names, the script leaves that kind out and
  asks again.
  Without it, the slot is any of the lines'
  kinds. `fleetlayer lease run` takes at most five kinds, so with more than five lines a run asks for five:
  `local` first, then the four others with the most slots free now (from `fleetlayer lease list`; for a light run,
  the box's light kind where it has one), ties going in an order that moves with each run. So an empty box is never
  left out, and every box gets used. `sync` and `clean` still reach every line.

Without `.dev-host`, `scripts/on-dev` stops and says to write one or to run the command on this machine, and the commit
hook runs cargo here as before.

## Notes

- A remote box needs `rsync`, `systemd-run`, `curl`, `unzip` and rustup's `~/.cargo/bin`. The toolchain comes from
  rustup, so the first run on a box can spend a minute installing it.
- `fetch` copies from the box the last run used (`.dev-host-last`, also gitignored).
- Builds go to one target per worker on each box (`<root>/targets/<slot>`), not one per worktree. A run gets it as
  `CARGO_TARGET_DIR`, so a worker's new worktree starts warm. A box then holds a target per worker rather than one per
  branch (about 33 GB each, which filled a box's disk). `fetch target/…` copies from it. It isn't a `target` link in
  the copy: cigen refuses a step that writes through a link out of the project, so tests that load cigen's own
  `.cigen` from the copy would fail. The worker (the slot) is `CIGEN_ON_DEV_SLOT`, or this machine and the herdr tab's
  label (`cigen tools`, which outlives a resume), or this machine and the repository's main checkout without a tab.
  It's in lower case, with other characters as `-`, and a slot that's empty or starts with `.` is refused. A copy's
  own `target/` from before is deleted on its next run.
- Cargo never deletes a build it no longer uses: each change to `Cargo.lock`, the flags or the features leaves a whole
  set of test binaries behind (one per file in `tests/`). So before and after each run, a target holding more than
  `CIGEN_ON_DEV_TARGET_MB` (default 40960, 40 GB: a whole test run's build takes about 33) is deleted, with a note,
  and the next run builds from cold. Runs use no compiler cache: with the boxes' kache as `RUSTC_WRAPPER`, a doctest
  failed with E0460 ("found possibly newer version of crate"), since a crate's cached `.rmeta` and `.rlib` came from
  different compiles, and it hit 0.4 to 2.4% of crates in a worker's own target. A run empties `RUSTC_WRAPPER` and
  `CARGO_BUILD_RUSTC_WRAPPER`, so a box that sets either still builds without one. `scripts/on-dev clean` deletes this
  checkout's copy, never the worker's target. Each copy's `.on-dev-owner` names the machine and the worktree it came from, and
  `scripts/on-dev clean --merged` deletes, on every box, this machine's copies of worktrees that are gone (no checkout
  at that path any more) or done: no uncommitted changes, merged into their repository's `origin/main` but not at its
  tip (a worktree just branched keeps its warm copy), and never a main checkout. A copy a lease names, or whose
  worktree a run holds the lock of, stays. So does a copy with no owner (made before owners): it's listed with its
  size, to delete by hand. It also deletes this machine's workers' targets (each target's `.on-dev-owner` names its
  machine) that no run has used for `CIGEN_ON_DEV_IDLE_DAYS` (default 14), unless a run holds that worker's lock here
  or on the box.
- Stopping a run (Ctrl-C, or `kill` with INT or TERM) withdraws its lease if it's still waiting, or releases it.
- A worker's runs on the same box take turns, from the copy to the end of the command, so one run's copy never
  rewrites the files another is building. The lock is a folder per box and worker in this machine's
  `~/.local/state/cigen-on-dev/locks` (or `$XDG_STATE_HOME`'s), shared by every clone, since two clones can have the
  same slot. The commit hook's clippy and test wait on each other there, and so do runs from two of a worker's
  worktrees. The box is known only once a slot is granted, so a run tries the lock inside its slot. When a live run
  holds it, the run gives the slot back, waits for that lock with no slot, then asks for a slot again (#798): a run
  that waited inside its slot once held it 53 minutes while the box sat idle. A lock whose process is gone is taken
  over at once by the one run that moves its `pid` file away first.
- A run also locks its worker's target on the box (`flock` on `<root>/locks/<slot>`), from the cap's check before the
  command to its check after it. Runs with the same slot from another machine (one `CIGEN_ON_DEV_SLOT` on two) then
  wait too, so a target over the cap is never deleted under another run's build. A Mac's `local` box has no `flock`,
  and there this machine's lock covers it.
- An agent that commits in the background (`setsid nohup git commit … > log`) should run the commit under a terminal,
  `script -qfec 'git commit -F msg' /dev/null`: with no terminal and its output in a file, lefthook was twice left
  waiting on its pseudo-terminal after clippy finished, with no command running, and the commit never ended.
- A lease that answers "may not" means this session isn't allowed that pool or kind: ask whoever runs the boxes.

---
title: pydantic
description:
  pydantic's CI ported to cigen for an estimate from its last 99 commits of what the planner and the mixed-OS matrix
  split would have skipped, and why the port isn't shorter than the original.
project: pydantic/pydantic
repository: https://github.com/pydantic/pydantic
commit: 10737eebc71a7d079cbd8f8522315c912e89a029
studied: 2026-12-15
draft: true
---

<!--
Not for publishing as it stands. A case study must show cigen's broader benefits, not job skipping alone (CLAUDE.md,
"Docs and website"), and this port is longer than the YAML it replaces. pydantic fails the fit check in CLAUDE.md: its
CI is mostly unique jobs and explicit matrices, with few repeated blocks for modules to replace. Kept as a draft for its
figures and for the module gaps it found (#783 to #786).

The port is ~/Notes/Agents/cigen/pydantic-port/pyd-three.yml (written by hand for `cigen replay`, not public). The
replays ran with binaries built from main at 83422af1, one of them with `config::split_matrix` turned off.
-->

pydantic is a data validation library for Python. Its core, pydantic-core, is written in Rust and lives in the same
repository. Its main CI workflow runs 47 wheel builds across platforms and interpreters. It tests the core and the
library on Linux, macOS and Windows, on CPython 3.11 to 3.15, PyPy and GraalPy.

We ported the jobs that run on a push to `main` to a cigen config with `skip: planner`, without changing pydantic, and
replayed the last 99 first-parent commits up to the commit above (2 November to 3 December 2026).

**The estimate: 2,136 of 11,187 job runs skipped (19.1%).** Without the [mixed-OS matrix split](/docs/skipping/#jobs-the-planner-leaves-out), it
is 1,128 (10.1%). The split nearly doubles what the planner skips here. Two matrices mix Linux, macOS and Windows, and a
matrix job used to run whole whenever any entry had to run. One of them needs the 28 PGO wheel builds, so those ran too.

## The project's CI

`.github/workflows/ci.yml` is 1,315 lines and `codspeed.yml` 76. The port covers 23 jobs, about 1,081 of those lines.
It leaves out the six jobs that run only on a tag or a pull request (the two releases, the tweet, the coverage comment,
the Python debug build and the pydantic build they share).

| Group           | Jobs                                                                                                                      |
| --------------- | ------------------------------------------------------------------------------------------------------------------------- |
| Wheels          | `core-build` (19 entries), `core-build-pgo` (28), `core-test-builds-os` (5), `core-test-builds-arch`, `core-build-sdist`  |
| Core tests      | `core-test-os` (3), `core-test-graalpy`, `core-test-msrv`, `core-test-debug`, `core-build-pyemscripten`, `core-bench`     |
| Library tests   | `test` (23 entries), `test-plugin`, `test-mypy`, `test-typechecking-integration`, `test-typing-extensions`, `test-memray` |
| Docs and others | `lint`, `docs-build`, `deploy-docs`, `coverage-combine`, `test-pyemscripten`, `codspeed-profiling`                        |

`needs` joins the wheel group: `core-test-builds-arch` needs `core-build`, and `core-test-builds-os` needs `core-build`
and the PGO builds. `core-test-builds-os` and `core-test-os` are the two mixed-OS matrices, the matrix split's case.

## The port

The port is three workflows, split by groups of jobs that don't need each other, since GitHub refuses a workflow file
over 512,000 bytes. With cigen's main at 83422af1 they generate to 154,622 bytes (`ci`), 70,293 (`core`) and 476,751
(`wheels`, 53 jobs once its matrices are split). As one workflow, the same config came to 756,127 bytes before the
per-job size cuts (#755).

Each job names what it reads through input groups:

```yaml
# fragment
input_groups:
  uv:
    [
      '/pyproject.toml',
      '/uv.lock',
      'pydantic-core/pyproject.toml',
      'pydantic-core/uv.lock',
    ]
  core: ['pydantic-core/**']
  pydantic: ['pydantic/**', '/README.md', '/HISTORY.md', '/LICENSE']
```

A core test job, as ported:

```yaml
# fragment
core-test-os:
  image: ${{ matrix.os }}-latest
  modules:
    - rust: { toolchain: stable, path: pydantic-core }
  inputs: ['@core', '@pydantic', '@tests_root', '@uv']
  github:
    name: core / Test on ${{ matrix.os }}
    strategy:
      fail-fast: false
      matrix:
        os: [ubuntu, macos, windows]
  steps:
    - uses: astral-sh/setup-uv@v10.2.0
      with: { enable-cache: true }
    - run: uv sync --all-packages --group testing-extra
    - run: uv run pytest tests/pydantic_core
    - run: cargo test
      working-directory: pydantic-core
```

For the replay, each job also lists `.github/workflows/ci.yml` as an input. A replay applies one config to every
commit, so a change to pydantic's workflow in its history stands in for the config change a cigen user would make. A
real config wouldn't list it: the job's own definition is in its hash.

## The estimate

| Replay                | Runs skipped            | Minutes saved (jobs with a known duration) |
| --------------------- | ----------------------- | ------------------------------------------ |
| With the matrix split | 2,136 of 11,187 (19.1%) | 5,124 of 33,551                            |
| Without it            | 1,128 of 11,187 (10.1%) | 2,265 of 33,551                            |

The split skips the two mixed-OS matrices' entries in the plan on 36 commits. That avoids 288 entry starts, plus 1,008
starts of the 28 PGO wheel builds the entries need. Durations are known for 14 of those builds, and they come to 2,858 runner
minutes. The minutes column covers only jobs with a duration in the file the replay was given, so it understates both
rows.

On 32 of the 99 commits nothing skips.

### What the estimate assumes

- Every commit is a push of its own, and every run passes.
- Image tags and actions by tag never move (`--assume-fixed-images`), so it's an upper bound for jobs that use them.
- Windows jobs count as skipping like any other.

## Why the port isn't shorter

The port is 1,184 lines, against about 1,081 for the same jobs in pydantic's YAML. Its steps take about 490 lines, the
matrices about 250 (the wheel targets are real data), the per-job names, strategies and permissions about 130, and the
inputs about 110. cigen saves less than it adds here:

- **The `python` module can't replace the setup-uv and `uv sync` steps** in 19 jobs, about 75 lines. pydantic tests
  PyPy, free-threaded builds (`3.14t`) and prereleases, which the module refuses (#783). Its sync lines use
  `--all-packages`, `--all-extras` and `--only-group`, which the module can't pass (#784).
- **No module builds wheels.** A `maturin` module would replace about 12 lines in each of the three wheel build jobs
  (#785).
- **No module sets up Pyodide.** A `pyodide` module would replace about 15 lines in each of the two WebAssembly jobs
  (#786).

With all four, the port would be about 970 lines, still most of pydantic's own size. The rest is what makes pydantic's
CI pydantic's: its matrices, commands and job names.

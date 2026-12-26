---
title: Polars
description: Polars' Rust and Python CI ported to cigen in 53% less YAML. One job builds the wheels for the whole Python test matrix. Over 300 commits it used 8.8% fewer job-minutes than Polars' path filters.
project: pola-rs/polars
repository: https://github.com/pola-rs/polars
commit: 71a2952bb78adee35f80ed4e6dd183b8aee5ceca
studied: 2026-12-17
draft: false
---

Polars is a DataFrame library written in Rust, with a Python package on top. One repository holds 35 Rust crates under
`crates/`, the Python package and its tests under `py-polars/`, and two Python plugins (`polars-iceberg` and
`polars-database`) that are Rust extensions too. Its pull request CI is nine workflow files: Rust tests, Rust lints,
Python tests on four Python versions and Windows, Python lints, the Iceberg plugin's tests, a few checks across the
repository, and the Rust and Python docs builds. Each file has a `paths:` filter that decides whether it runs at all.

We ported those nine workflows to one cigen config, without changing Polars, and replayed 300 commits of its history
with a cigen built from main. What we found:

- **One build for the whole Python matrix.** Each of Polars' six Linux Python test jobs builds the Rust runtime and
  both plugins before it tests, about 6 minutes a job with the disk cleanup it needs. The port builds them once as
  wheels and hands the wheels to all six jobs and the Iceberg plugin job. That's 27 fewer job-minutes each time the
  Python tests run, and 5 more in the Iceberg plugin job.
- **392 lines of config in place of 827,** 53% less. The setup steps (checkout, Rust and Python toolchains, caches)
  come from cigen's `rust` and `python` modules. The config names 12 actions, each pinned to a commit, where Polars'
  ported jobs name 48.
- **8.8% fewer job-minutes than Polars' own path filters** over the 300 commits, almost all of it from the wheels.
- **Skipping adds little for Polars.** Nearly every commit touches `crates/` or `py-polars/`, and most jobs build or
  test both. The Python tests still ran on 288 of the 300 commits, against 291 with Polars' filters. The jobs that
  skip most are small ones: `cargo deny` skipped on 91% of commits, the bytecode parser test on 80% and the Python docs
  build on 76%.

We found no false skip: every job cigen skipped where Polars' filter would have run it had no changed file it reads.

## How Polars decides what runs

Each workflow has a `paths:` filter on `pull_request` and `push`. `test-python.yml` runs on any change to `Cargo.lock`,
`py-polars/**`, `docs/source/src/python/**`, `crates/**` or the workflow itself; `test-rust.yml` on `crates/**`,
`examples/**`, `Cargo.toml`, `Cargo.lock` and `rust-toolchain.toml`; `lint-rust.yml` on those and the Python
package's Rust code, the plugins and `deny.toml`. A filter decides for the whole workflow: when it matches, every job
in the file runs. That includes `rustfmt` and `cargo deny`, which reads only the manifests and `Cargo.lock`.

Over the 300 commits, those filters cut 11% of the job-minutes that every job on every commit would cost. Most commits
touch `crates/`, and `crates/` starts the Rust tests, the Rust lints, the docs build and the whole Python matrix.

A filter can't tell you what it misses, but [`cigen explain`](/docs/cli/) and
[`cigen unclaimed`](/docs/cli/#cigen-unclaimed) can. Two cases, read from Polars' config
and counted over the 300 commits:

- **The Rust docs build skips dependency bumps.** `docs-rust.yml` runs `make doctest` on changes to `crates/**` and to the workflow file.
  Five commits changed only `Cargo.lock` (`url`, `unicode-width`, `pin-project-lite`, `serde_json` and `ecdsa` bumps),
  and the doctests didn't run on any of them. In the port the rust module hashes `Cargo.lock`, so the docs job ran on
  all five.
- **The released Iceberg plugin isn't tested against a changed runtime.** One job installs the published
  `polars-iceberg` 0.1.1 next to the Polars built from the commit. Its filter lists the Iceberg crates and tests, so a
  change to the runtime it loads, anywhere in `crates/`, doesn't start it. In the port the job needs the wheels job,
  so it runs whenever the runtime changes: on 258 commits Polars' filter skipped.

## The same CI with cigen

The port is one file. A `rust` template carries what every Rust job shares (the toolchain, the environment and the
inputs), and the `rust` module installs the toolchain `rust-toolchain.toml` pins and caches `target/` with
`Swatinem/rust-cache`. Python jobs use the `python` module with `install: false`: Polars installs its loose
requirements files with `uv pip` in a step of its own, and the module only installs the Python version.

```yaml
# .cigen/config.yml
provider: github

templates:
  rust:
    toolchains: [rust]
    github: { if: '!github.event.pull_request.draft' }
    env: { RUSTFLAGS: -C debuginfo=0, RUST_BACKTRACE: '1' }
    inputs: ['crates/**', 'Cargo.toml']
  requirements:
    # The requirements files polars' Python test jobs install from, with uv, as polars' CI does.
    env: { PYTHONUTF8: '1' }
    inputs: ['py-polars/requirements-dev.txt', 'py-polars/requirements-ci.txt']

workflows:
  ci:
    skip: planner
    jobs:
      # --- Rust ---
      rust-test:
        extends: rust
        modules: [rust]
        matrix: { os: [ubuntu-latest, windows-latest] }
        image: ${{ matrix.os }}
        inputs: ['examples/**']
        steps:
          - uses: jlumbroso/free-disk-space@54081f138730dfa15788a46383842cd2f914a1be # v1.3.1
            if: runner.os == 'Linux'
          - run: cargo test --lib --tests --bins --all-features -p polars-arrow -p polars-cli -p polars-compute -p polars-core -p polars-defs -p polars-io -p polars-io-ext-ffi -p polars-lazy -p polars-ops -p polars-parquet -p polars-plan -p polars-row -p polars-sql -p polars-stream -p polars-time -p polars-utils
            shell: bash
          - run: cargo test --lib -p polars-iceberg
            if: runner.os == 'Linux'
            shell: bash
      rust-integration:
        extends: rust
        modules: [rust]
        matrix: { os: [ubuntu-latest, windows-latest] }
        image: ${{ matrix.os }}
        inputs: ['examples/**']
        steps:
          - uses: jlumbroso/free-disk-space@54081f138730dfa15788a46383842cd2f914a1be # v1.3.1
            if: runner.os == 'Linux'
          - run: cargo test --all-features -p polars --test it
            shell: bash
      check-features:
        extends: rust
        modules:
          - rust: { tools: [cargo-hack] }
        inputs: ['pyo3-polars/**']
        steps:
          - uses: jlumbroso/free-disk-space@54081f138730dfa15788a46383842cd2f914a1be # v1.3.1
          - run: cargo hack check -p polars --each-feature --no-dev-deps && cargo check -p polars-stream
          - run: cargo check -p pyo3-polars --no-default-features --features pyo3-polars/derive,polars/bigidx
      check-dsl-schema:
        extends: rust
        modules: [rust]
        steps:
          - uses: jlumbroso/free-disk-space@54081f138730dfa15788a46383842cd2f914a1be # v1.3.1
          - run: cargo build --all-features
          - run: ./target/debug/dsl-schema check-hashes
      clippy-nightly:
        toolchains: [rust, python]
        extends: rust
        modules:
          - rust: { components: [clippy] }
        inputs:
          - 'examples/**'
          - 'pyo3-polars/**'
          - 'py-polars/src/**'
          - 'py-polars/Cargo.toml'
          - 'py-polars/polars-database/**'
          - 'py-polars/polars-iceberg/**'
          - 'py-polars/runtime/**'
          - 'docs/source/src/rust/**'
          - 'tools/cargo-fail-warning.py'
        steps:
          - run: python3 tools/cargo-fail-warning.py clippy --workspace --all-targets --all-features --locked -- -W clippy::dbg_macro
      clippy-stable:
        toolchains: [rust, python]
        extends: rust
        modules:
          - rust: { toolchain: stable, components: [clippy] }
        inputs:
          - 'examples/**'
          - 'pyo3-polars/**'
          - 'py-polars/src/**'
          - 'py-polars/Cargo.toml'
          - 'py-polars/polars-database/**'
          - 'py-polars/polars-iceberg/**'
          - 'py-polars/runtime/**'
          - 'docs/source/src/rust/**'
          - 'tools/cargo-fail-warning.py'
        steps:
          - run: python3 tools/cargo-fail-warning.py clippy --all-targets --locked -- -W clippy::dbg_macro
      rustfmt:
        toolchains: [rust]
        modules:
          - rust: { components: [rustfmt], cache: false }
        inputs:
          - 'crates/**'
          - 'examples/**'
          - 'pyo3-polars/**'
          - 'py-polars/**/*.rs'
          - 'docs/source/src/rust/**'
          - 'rustfmt.toml'
        steps:
          - run: cargo fmt --all --check
      miri:
        toolchains: [rust]
        modules:
          - rust: { components: [miri], cache: false }
        inputs: ['crates/**', 'Cargo.toml']
        env:
          MIRIFLAGS: -Zmiri-disable-isolation -Zmiri-ignore-leaks -Zmiri-disable-stacked-borrows
          POLARS_ALLOW_EXTENSION: '1'
          POLARS_OVERRIDE_TOTAL_MEMORY_MB: '1000'
        steps:
          - uses: jlumbroso/free-disk-space@54081f138730dfa15788a46383842cd2f914a1be # v1.3.1
          - run: cargo miri setup
          - run: cargo miri test --features object -p polars-core
      deny:
        toolchains: [rust]
        modules:
          - rust: { tools: [cargo-deny], cache: false }
        inputs:
          - 'deny.toml'
          - 'Cargo.toml'
          - 'crates/*/Cargo.toml'
          - 'py-polars/**/Cargo.toml'
          - 'pyo3-polars/**/Cargo.toml'
        steps:
          - run: cargo deny check
      rust-docs:
        extends: rust
        modules:
          - rust: { components: [rust-docs] }
        env:
          RUSTDOCFLAGS: --cfg docsrs -D warnings --allow=rustdoc::redundant-explicit-links
        steps:
          - run: make doctest
            working-directory: crates

      # --- Python ---
      # Builds the runtime and both plugins once. They're abi3, so the Linux wheels serve every Python the
      # matrix tests, and the plan can skip this job while the tests restore its wheels.
      python-wheels:
        toolchains: [rust, python]
        extends: rust
        inputs:
          - 'py-polars/runtime/**'
          - 'py-polars/polars-iceberg/**'
          - 'py-polars/polars-database/**'
          - 'py-polars/src/**'
          - 'py-polars/Cargo.toml'
        modules:
          - python: { version: '3.14', install: false }
        artifacts: [{ path: py-polars/dist }]
        steps:
          - uses: jlumbroso/free-disk-space@54081f138730dfa15788a46383842cd2f914a1be # v1.3.1
          - run: pip install 'maturin>=1.15.0'
          - run: maturin build --profile dev --manifest-path py-polars/runtime/polars-runtime-32/Cargo.toml --features numa --out py-polars/dist
          - run: maturin build --profile dev --manifest-path py-polars/polars-iceberg/Cargo.toml --out py-polars/dist
          - run: maturin build --profile dev --manifest-path py-polars/polars-database/Cargo.toml --out py-polars/dist
      python-test:
        toolchains: [python]
        extends: requirements
        needs: [python-wheels]
        matrix:
          - { python: '3.11', variant: default, morsel: '100000' }
          - { python: '3.12', variant: default, morsel: '100000' }
          - { python: '3.13', variant: default, morsel: '100000' }
          - { python: '3.14', variant: default, morsel: '100000' }
          - { python: '3.14', variant: default, morsel: '4' }
          - { python: '3.14', variant: in_memory, morsel: '100000' }
        inputs:
          - 'py-polars/src/**'
          - 'py-polars/tests/**'
          - 'py-polars/pyproject.toml'
          - 'docs/source/src/python/**'
        modules:
          - python: { version: '${{ matrix.python }}', install: false }
        env:
          POLARS_IDEAL_MORSEL_SIZE: '${{ matrix.morsel }}'
          POLARS_TIMEOUT_MS: '60000'
          # Slow tests are too slow with a tiny morsel size; pull requests run them on 3.14 only.
          EXTRA_PYTEST_MARKERS: "${{ (matrix.morsel == '4' || (github.event_name == 'pull_request' && matrix.python != '3.14')) && ' and not slow' || '' }}"
        steps:
          - run: pip install uv
          - run: |
              uv pip install --system -U typing-extensions
              uv pip install --system --compile-bytecode -r requirements-dev.txt -r requirements-ci.txt --index-strategy=unsafe-best-match
              uv pip uninstall --system polars-runtime-32 polars-runtime-64 polars-runtime-compat
              uv pip install --system --no-deps -e .
              uv pip install --system --no-deps --no-index --find-links dist polars-runtime-32 polars-iceberg polars-database
            working-directory: py-polars
          - uses: ts-graphviz/setup-graphviz@6005aebc0168bb7f1c4b55f1e611648e57fb15d0 # v2
          - run: |
              python tests/docs/run_doctest.py
              pytest tests/docs/test_user_guide.py -m docs
            if: github.event_name != 'push' && matrix.python == '3.14' && matrix.variant == 'default'
            working-directory: py-polars
          - run: pytest -n auto -m "not release and not benchmark and not docs$EXTRA_PYTEST_MARKERS"
            if: matrix.variant == 'default'
            working-directory: py-polars
          - run: pytest -n auto -m "not release and not benchmark and not docs$EXTRA_PYTEST_MARKERS"
            if: matrix.variant == 'in_memory'
            env: { POLARS_ENGINE_AFFINITY: in-memory }
            working-directory: py-polars
          - run: pytest -n auto -m "not release and not benchmark and not docs$EXTRA_PYTEST_MARKERS" tests/unit/io/
            if: matrix.variant == 'default'
            env: { POLARS_FORCE_ASYNC: '1' }
            working-directory: py-polars
          - run: |
              pytest -n auto -m "not release and not benchmark and not docs$EXTRA_PYTEST_MARKERS" tests/unit/io/test_multiscan.py
              pytest -n auto -m "not release and not benchmark and not docs$EXTRA_PYTEST_MARKERS" tests/unit/io/test_scan_row_deletion.py
              pytest -n auto -m "not release and not benchmark and not docs$EXTRA_PYTEST_MARKERS" tests/unit/io/test_iceberg.py
              pytest -n auto -m "not release and not benchmark and not docs$EXTRA_PYTEST_MARKERS" tests/unit/io/test_iceberg_plugin_suite.py
            if: matrix.variant == 'default'
            env: { POLARS_FORCE_EMPTY_READER_CAPABILITIES: '1' }
            working-directory: py-polars
          - run: |
              for d in pandas pyarrow fsspec matplotlib backports.zoneinfo connectorx pyiceberg deltalake xlsx2csv; do
                pip uninstall "$d" -y
                python -c 'import polars'
              done
            trust_inputs: uninstalls packages by name and imports polars, which the job's inputs cover
            if: matrix.python == '3.14'
            working-directory: py-polars
      # Windows can't take the Linux wheels: it builds its own, as polars' job does.
      python-test-windows:
        toolchains: [rust, python]
        extends: requirements
        image: windows-latest
        inputs:
          - 'crates/**'
          - 'Cargo.toml'
          - 'py-polars/src/**'
          - 'py-polars/tests/**'
          - 'py-polars/pyproject.toml'
          - 'py-polars/runtime/**'
          - 'py-polars/polars-iceberg/**'
          - 'py-polars/polars-database/**'
          - 'py-polars/Cargo.toml'
        modules:
          - rust
          - python: { version: '3.14', install: false }
        env:
          RUSTFLAGS: -C debuginfo=0
          RUST_BACKTRACE: '1'
          POLARS_IDEAL_MORSEL_SIZE: '100000'
          POLARS_TIMEOUT_MS: '60000'
        steps:
          - run: Set-ItemProperty -Path 'HKLM:\SYSTEM\CurrentControlSet\Control\FileSystem' -Name 'LongPathsEnabled' -Value 1
            shell: powershell
            trust_inputs: a runner setting that lets paths pass 260 characters
          - uses: ts-graphviz/setup-graphviz@6005aebc0168bb7f1c4b55f1e611648e57fb15d0 # v2
          - run: pip install uv
          - run: |
              uv pip install --system -U typing-extensions
              uv pip install --system --compile-bytecode -r requirements-dev.txt -r requirements-ci.txt --index-strategy=unsafe-best-match
              uv pip uninstall --system polars-runtime-32 polars-runtime-64 polars-runtime-compat
              uv pip install --system --no-deps -e .
              maturin build --profile dev --manifest-path runtime/polars-runtime-32/Cargo.toml --features numa --out dist
              maturin build --profile dev --manifest-path polars-iceberg/Cargo.toml --out dist
              maturin build --profile dev --manifest-path polars-database/Cargo.toml --out dist
              uv pip install --system --no-deps --no-index --find-links dist polars-runtime-32 polars-iceberg polars-database
            shell: bash
            working-directory: py-polars
          - run: pytest -n auto -m "not release and not benchmark and not docs"
            shell: bash
            working-directory: py-polars
          - run: |
              pytest -n auto -m "not release and not benchmark and not docs" tests/unit/io/test_multiscan.py
              pytest -n auto -m "not release and not benchmark and not docs" tests/unit/io/test_scan_row_deletion.py
              pytest -n auto -m "not release and not benchmark and not docs" tests/unit/io/test_iceberg.py
              pytest -n auto -m "not release and not benchmark and not docs" tests/unit/io/test_iceberg_plugin_suite.py
            env: { POLARS_FORCE_EMPTY_READER_CAPABILITIES: '1' }
            shell: bash
            working-directory: py-polars
      iceberg-released-plugin:
        toolchains: [python]
        extends: requirements
        needs: [python-wheels]
        inputs:
          - 'py-polars/src/**'
          - 'py-polars/tests/**'
          - 'py-polars/pyproject.toml'
        modules:
          - python: { version: '3.14', install: false }
        env: { POLARS_TIMEOUT_MS: '60000' }
        steps:
          - run: pip install uv
          - run: |
              uv pip install --system -U typing-extensions
              uv pip install --system --compile-bytecode -r requirements-dev.txt -r requirements-ci.txt --index-strategy=unsafe-best-match
              uv pip uninstall --system polars-runtime-32 polars-runtime-64 polars-runtime-compat
              uv pip install --system --no-deps -e .
              uv pip install --system --no-deps --no-index --find-links dist polars-runtime-32
              uv pip install --system --no-deps "polars-iceberg==0.1.1"
              python -c 'import polars_iceberg'
            working-directory: py-polars
            trust_inputs: the inline program only imports the plugin the step installed
          - run: pytest -n auto -m "not release and not benchmark and not docs" tests/unit/io/test_iceberg.py tests/unit/io/test_iceberg_plugin.py tests/unit/io/test_iceberg_plugin_suite.py tests/unit/io/test_iceberg_delete.py tests/unit/sql/test_catalogs.py
            working-directory: py-polars
      iceberg-released-polars:
        toolchains: [rust, python]
        always_run: true # installs the newest polars from PyPI
        matrix: { polars: ['2.1.0', latest] }
        inputs:
          - 'py-polars/polars-iceberg/**'
          - 'Cargo.toml'
          - 'crates/**'
          - '.github/scripts/smoke_test_polars_iceberg.py'
        modules:
          - python: { version: '3.13', install: false }
        steps:
          - uses: PyO3/maturin-action@e83996d129638aa358a18fbd1dfb82f0b0fb5d3b # v1
            with:
              command: build
              args: --manifest-path py-polars/polars-iceberg/Cargo.toml --out dist
              manylinux: auto
              maturin-version: 1.15.0
          - run: |
              pip install "polars${{ matrix.polars != 'latest' && format('=={0}', matrix.polars) || '' }}" "pyiceberg[sql-sqlite]==0.12.*" pyarrow
              pip install --no-deps --force-reinstall --no-index --find-links dist polars-iceberg
            trust_inputs: installs the released polars the matrix names, and the plugin the step before built
          - run: python .github/scripts/smoke_test_polars_iceberg.py
      bytecode-parser:
        toolchains: [python]
        inputs:
          - 'py-polars/src/**'
          - 'py-polars/runtime/**'
          - '.github/scripts/test_bytecode_parser.py'
        modules:
          - python: { version: '3.11', install: false }
        env:
          PYTHONPATH: 'py-polars/src:py-polars/runtime/polars-runtime-32:py-polars'
        trust_inputs:
          env.PYTHONPATH: 'the three folders are under py-polars/src and py-polars/runtime, which are inputs'
        steps:
          - run: pip install ipython numpy pytest
          - run: pytest .github/scripts/test_bytecode_parser.py
      python-docs:
        toolchains: [python]
        inputs: ['py-polars/docs/**', 'py-polars/src/polars/**']
        modules:
          - python: { version: '3.14', install: false }
        steps:
          - run: pip install uv
          - run: |
              uv pip install --system --no-deps -e ..
              uv pip install --system -r requirements-docs.txt
            working-directory: py-polars/docs
          - run: make html
            env: { POLARS_VERSION: main }
            working-directory: py-polars/docs

      # --- Lint ---
      ruff:
        toolchains: [python]
        inputs:
          - 'py-polars/**/*.py'
          - 'py-polars/pyproject.toml'
          - 'py-polars/requirements-lint.txt'
        steps:
          - uses: astral-sh/ruff-action@4919ec5cf1f49eff0871dbcea0da843445b837e6 # v3
            with:
              version-file: py-polars/requirements-lint.txt
              args: --version
          - run: ruff check --no-fix
          - run: ruff format --diff
      type-check:
        toolchains: [python]
        matrix: { python: ['3.11', '3.14'] }
        inputs:
          - 'py-polars/src/**'
          - 'py-polars/tests/**'
          - 'py-polars/pyproject.toml'
          - 'py-polars/requirements-dev.txt'
          - 'py-polars/requirements-lint.txt'
        modules:
          - python: { version: '${{ matrix.python }}', install: false }
        steps:
          - run: pip install uv
          - run: |
              uv pip install --system -r requirements-dev.txt -r requirements-lint.txt
              mypy
              pyrefly check
              pyrefly coverage check --public-only src
            working-directory: py-polars
      lint-global:
        inputs:
          - '**/*.md'
          - '**/*.toml'
          - 'dprint.json'
          - '_typos.toml'
          - 'Makefile'
          - 'crates/**'
          - 'py-polars/**'
          - 'docs/**'
        steps:
          - uses: dprint/check@9cb3a2b17a8e606d37aae341e49df3654933fc23 # v2.3
          - uses: crate-ci/typos@bee27e3a4fd1ea2111cf90ab89cd076c870fce14 # v1.48.0
          - run: sudo apt-get update && sudo apt-get install -y ripgrep
          - run: make check-fixme
```

The modules read two of Polars' files. Polars pins its Rust toolchain:

```toml title="rust-toolchain.toml"
[toolchain]
channel = "nightly-2026-09-01"
```

and the workspace's `Cargo.toml` (shortened here) is where the `rust` module finds the workspace:

```toml title="Cargo.toml"
[workspace]
resolver = "2"
members = ["crates/*"]
```

## One build for the Python matrix

Polars tests its Python package on Python 3.11, 3.12, 3.13 and 3.14, plus two 3.14 variants: a tiny morsel size and
the in-memory engine. Each of those six Linux jobs frees disk space and runs `maturin develop` for the runtime and
both plugins before it tests. Over 12 runs, those steps took a median of between 5.8 and 6.5 minutes in each of the
six jobs, 36.8 minutes in all.

The runtime and plugins are built against Python's stable ABI (`abi3-py311` and `abi3-py310` in their `Cargo.toml`),
so one Linux build loads on every Python version the matrix tests. The port's `python-wheels` job builds the three
wheels once, with the same `dev` profile `maturin develop` uses, and hands `py-polars/dist` on to the jobs that need it:

```yaml
# fragment
python-wheels:
  artifacts: [{ path: py-polars/dist }]
python-test:
  needs: [python-wheels]
```

The six test jobs install the wheels from `dist` instead of building. When a commit changes only Python tests, the
wheels job's inputs haven't changed, so the plan skips it and the test jobs restore its wheels from the
last run that built them (see [handing outputs on](/docs/skipping/#handing-outputs-on-with-artifacts)). Windows can't
load Linux wheels, so `python-test-windows` still builds its own.

The wheels job took 9.9 minutes on GitHub Actions in place of those 36.8, so each run of the Python tests costs 27
fewer job-minutes. The Iceberg plugin job installs the same runtime wheel instead of building it, which brings it from 8.8
minutes to 3.4. Over the 300 commits, the wheels job ran on 277. It skipped on 23 that changed none of the code it builds, most of them changes to
Python tests only.

## What runs less

Over the 300 commits, every job of the port on every commit would cost 80,100 job-minutes, and Polars' path filters
bring Polars' own jobs to 80,584. With cigen the port used 73,462: 8.8% fewer than Polars' filters.

| Job                          | Polars' filter ran it | cigen ran it | Minutes a run |
| ---------------------------- | --------------------: | -----------: | ------------: |
| Python tests (each of seven) |                   291 |          288 |     11.1–56.5 |
| Wheels (new in the port)     |                  none |          277 |           9.9 |
| Rust tests (each of four)    |                   257 |          256 |      4.6–11.0 |
| `check-features`             |                   257 |          256 |          18.5 |
| `miri`, `rustfmt`            |                   279 |          256 |      5.2, 0.3 |
| `cargo deny`                 |                   279 |           26 |           0.4 |
| Bytecode parser test         |                   211 |           61 |           1.0 |
| Python docs build            |                    72 |           72 |           7.5 |
| `ruff`, type checks          |                   210 |          209 |       0.2–0.8 |
| Iceberg plugin tests         |                    32 |      290–300 |       2.1–3.4 |

Most of the saving is the wheels: 27 minutes on each of the 288 commits that ran the Python tests is about 7,800
minutes, and the extra Iceberg runs above take some of that back. Skipping saves little here, because the jobs that cost the most (the Python tests, `check-features` and the Rust tests) build or test code in `crates/`,
and almost every Polars commit changes it.

The Iceberg rows cost the port minutes on purpose. `iceberg-released-polars` builds the plugin from the commit and
tests it with Polars 2.1.0 and with the newest Polars on PyPI. No file in the repository records which release is
newest, so the port runs the job on every commit (`always_run: true`). Polars' filter ran it on 32. The released-plugin job runs whenever the runtime changes, as
described above.

## Limits

- **The figures come from a replay.** `cigen replay` decides each job's run or skip from git history, assuming every
  run passed, on the first-parent history of `main`. Polars' filters are modelled by applying each workflow's
  `pull_request` `paths:` to each commit's changed files. Pull requests with several pushes aren't modelled on either
  side.
- **The minutes are an estimate.** They use median job times from Polars' own runs. The wheels job's time is the mean
  of its two runs on the fork, 9.7 and 10.2 minutes.
- **The port ran once on a fork, on the studied commit.** On cigen 0.9.0, [one run](https://github.com/cigen-dev/polars/actions/runs/50025303571) passed every
  job. [The next run](https://github.com/cigen-dev/polars/actions/runs/50048599396), on an empty commit, skipped all 27 jobs that can skip. Only the plan, the
  gate and the two Iceberg jobs set to `always_run` ran. Earlier runs on the fork needed three fixes. The Python test
  jobs had installed the runtime from PyPI, whose release has the same version number as the local build, so the port
  now installs the wheels with `--no-index`. The other two were cigen bugs, fixed in 0.9.0: the `rust` module's check
  for Miri always failed ([#889](https://github.com/DocSpring/cigen/pull/889)), and a planned job that installs Python
  never skipped ([#892](https://github.com/DocSpring/cigen/pull/892)).
- **Actions pinned by tag hide skipping in a replay.** A job that uses an action by tag counts as running on every
  commit, since no server records where a tag pointed in the past. With Polars' tags in the port, 12.1% of job runs
  skipped, and the port used 78,416 job-minutes, 2.7% fewer than Polars' filters. With each action pinned to a commit,
  18.2% skipped and the port used 73,462. The figures above are the pinned port's.
- **The config differs from Polars' workflows** in a few places:
  - The wheels job and the Windows job build with `maturin build` and install the wheels, where Polars runs
    `maturin develop` into a virtual environment. The Python jobs install into the job's Python with `uv pip
--system` rather than a virtual environment.
  - Polars' push-only job that builds once to save the Rust cache is left out: the `rust` module saves `target/` on
    the default branch's runs.
  - The draft pull request matrix, the free-threaded Python 3.15t steps and the `workflow_call` inputs Polars' release
    workflow uses are left out, as are the docs deploys.

## Try it on your repository

[`cigen replay`](/docs/replay/) runs the same estimate on your own history, with no CI, and
[`cigen explain`](/docs/cli/) shows what each job's key covers. The [converting guide](/docs/converting/) takes an
existing workflow to a cigen config.

## Method

- **Polars' config:** read at [71a2952bb](https://github.com/pola-rs/polars/tree/71a2952bb78adee35f80ed4e6dd183b8aee5ceca)
  (16 December 2026). The 827 lines are the non-blank, non-comment lines of the seven workflows ported whole, and of
  the build jobs of `docs-python.yml` and `docs-rust.yml` without their deploy steps. The port's 392 lines are counted
  the same way.
- **The replay:** the 300 first-parent commits on `main` from
  [5179fd7e2](https://github.com/pola-rs/polars/commit/5179fd7e259ccc9a9bf45c4771ba82f712977d2e) to 71a2952bb (21
  November to 16 December 2026): 8,700 job runs, with cigen 0.9.0.
- **Minutes:** each job's median time from the latest 15 successful `pull_request` runs of each workflow (135 runs,
  fetched 17 December 2026). Three of the Python runs were on draft pull requests, which run a smaller matrix, so the
  Python test jobs have 12. Each Python test job's time is its median less the steps the wheels replace. The wheels
  job's is the mean of its two runs on the fork.
- **Correctness:** we listed every commit where cigen skipped a job that Polars' filter would have run, with the
  files it changed. None changed a file the job reads. Most changed only workflow files, or Python code and tests that
  the Rust jobs don't read. The rest are crate sources the bytecode parser test doesn't read, crate changes that leave
  every manifest and `Cargo.lock` alone (for `cargo deny`), and one `.rst` page (for `ruff` and the type checks).

---
name: python
description: Set up Python and install a project's dependencies with uv or pip in a cigen job with `modules: [python]`. Use when a cigen job runs python, pytest, uv or pip, instead of writing setup-python, setup-uv, install and cache steps by hand.
---

# The `python` module

Add `python` to the job's `modules:` instead of writing setup and install steps:

```yaml
jobs:
  test:
    image: ubuntu-latest
    modules:
      - python: { groups: [test] }
    inputs: ['src/**', 'tests/**']
    steps:
      - run: uv run pytest
```

- GitHub Actions only, for now.
- Pin Python in `.python-version` (`3.12`) or with `requires-python` in `pyproject.toml`, rather than with `version:`.
  A loose version is fine: cigen resolves it to the newest release it takes in, and a new release reruns the job.
  `3.14t` (free-threaded), `pypy3.11` and a version with only prereleases (`3.15`) float the same way. In a `matrix:`
  job, write `version: '${{ matrix.python }}'`; a GitHub `strategy` matrix can't be resolved, so use a cigen
  `matrix:`.
- With a `uv.lock`, the module runs `uv sync --locked`; choose dependency groups with `groups:` and extras with
  `extras:`. For a uv workspace set `all_packages: true`. Use `all_extras: true` for every extra, and `only_groups:`
  for a job that needs a group without the project (`uv sync --only-group build`). Without one, a `requirements.txt` means pip; list other files in `requirements:`.
- Pin every requirement with `==` in requirements files, the complete set with every dependency (`pip-compile` or
  `uv pip compile` output). A loose one (`pytest>=8`) makes the job run every time, and the module installs with
  `--no-deps` and runs `pip check`, so a dependency the files leave out fails the job. `pip check` doesn't see an
  extra's dependencies (`requests[socks]` without `PySocks` passes): list them too, as `pip-compile` does.
- Don't add an install step; set `install: false` for a job that only needs Python. It needs no lockfile and caches nothing.
- For a project that isn't at the repository root, set `path:` to its directory.
- Don't add `pyproject.toml`, `uv.lock`, requirements files or `.python-version` to `inputs`: the module adds them.
  Declare the job's sources.
- Don't write `uses: actions/setup-python` or `astral-sh/setup-uv` beside the module.
- Leave `save_branch` unset to save from the repository's default branch, or set it to the branch your pushes merge
  into. On GitHub only it saves the cache, so pull requests restore its entries and never evict them from the
  repository's 10 GB cache. `save_branch: "*"` lets every branch save, as before.

Parameters: `version`, `package_manager`, `uv_version`, `install`, `groups`, `extras`, `all_packages`, `all_extras`,
`only_groups`, `requirements`, `cache`, `path`, `save_branch`. An unknown parameter is an error that names the closest one.

# `python` module

Installs Python at the version your project pins, installs its dependencies with uv or pip, and caches the downloads.
GitHub Actions only, for now.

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

## Parameters

| Parameter         | Default                                                                                                                         | Meaning                                                                                                |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------ |
| `version`         | what `.python-version` in `path` or the nearest folder above it says, else `requires-python` in `pyproject.toml`, else an error | a Python version (`3.12`, `3.12.8`) or a PEP 440 specifier (`>=3.12`)                                  |
| `package_manager` | `uv` with a `uv.lock` in `path`, else `pip` with a `requirements.txt` or with `install: false`                                  | `uv` or `pip`                                                                                          |
| `uv_version`      | `required-version` in the nearest `uv.toml` or `[tool.uv]`, else `latest`                                                       | the uv version (`0.13.13`, `0.13.x`, `>=0.13`, `latest`)                                               |
| `install`         | `true`                                                                                                                          | install the dependencies: `uv sync --locked`, or `pip install -r` each of `requirements`               |
| `groups`          | `[]`                                                                                                                            | with uv, dependency groups to install too (`--group`), such as `[test]`                                |
| `extras`          | `[]`                                                                                                                            | with uv, optional dependencies to install too (`--extra`)                                              |
| `all_packages`    | `false`                                                                                                                         | with uv, install every member of the uv workspace (`--all-packages`)                                   |
| `all_extras`      | `false`                                                                                                                         | with uv, install every optional dependency (`--all-extras`); not with `extras`                         |
| `only_groups`     | `[]`                                                                                                                            | with uv, install only these dependency groups, without the project (`--only-group`); not with `groups` |
| `requirements`    | `[requirements.txt]`                                                                                                            | with pip, the requirements files to install, relative to `path`                                        |
| `cache`           | `install`'s value                                                                                                               | cache the package manager's downloads                                                                  |
| `path`            | `.`                                                                                                                             | the directory holding `pyproject.toml` or the requirements files                                       |
| `save_branch`     | the repository's default branch                                                                                                 | the only branch that saves the download cache; other branches restore it. `"*"`: every branch saves    |

- The version file is `.python-version` (its first line that isn't a comment) in `path`, else in the nearest folder
  above it, up to the root. An empty one is an error. Without one, `requires-python` in `path`'s `pyproject.toml`
  decides.
- A loose version (`3.12`, `>=3.12`) floats: the job's hash covers the newest stable release it takes in, from the
  manifest `actions/setup-python` installs from, and the job installs that release. When Python 3.12.9 ships, a job on
  `3.12` reruns, and installs 3.12.9. An exact version (`3.12.8`) doesn't float.
- A version with no stable release yet (`3.15`) resolves to the newest prerelease it takes in
  (`3.15.0-alpha.5`), as setup-python's `allow-prereleases`, which the module sets, installs. Once 3.15.0 ships, the
  job reruns on it. A prerelease named exactly (`3.15.0a5`) is refused: name the version (`3.15`).
- A free-threaded build (`3.14t`, from 3.13 on) resolves its version the same way and installs that release's
  free-threaded build (`3.14.2t`).
- PyPy (`pypy3.11`, or `pypy-3.11`) resolves to the newest PyPy release for that Python, from PyPy's own release list,
  which setup-python installs from (`pypy3.11-v7.3.20`). A new PyPy release reruns the job. A release named exactly
  (`pypy3.11-v7.3.20`) doesn't float. With uv, uv gets the PyPy interpreter's path, since it can't read the version
  setup-python reports for PyPy.
- In a [`matrix:` job](/docs/jobs/#matrix), `version: '${{ matrix.python }}'` gives each instance its own Python, any
  of the forms above. Each instance's hash resolves its own version, so a new 3.14 release reruns only the `3.14t`
  instance.
- uv floats the same way, from Astral's release list, which `astral-sh/setup-uv` reads: with no `uv_version` and no
  `required-version`, the job uses, and hashes, the newest uv.
- The package manager is uv when `path` has a `uv.lock`, else pip when it has a `requirements.txt`, else an error.
  `groups`, `extras`, `all_packages`, `all_extras` and `only_groups` are for uv, `requirements` for pip. The cache
  needs the install. uv refuses `only_groups` with `groups`, and `all_extras` with `extras`, so cigen does too.
- With `all_packages`, uv installs every member of the workspace. `uv.lock` lists each member, so each member's
  `pyproject.toml`, `setup.py` and `setup.cfg` are inputs already, as for any path dependency.
- uv installs exactly what `uv.lock` says, so its hash is enough. pip installs whatever a loose requirement resolves to
  on the day, so every requirement must be pinned with `==` (or `===`): a loose one, a URL, a local path, `-e` or an
  option cigen doesn't know makes the job run every time, and `cigen explain` says which line. Files included with
  `-r` or `-c` are read the same way and become inputs. Pinned means the complete set, every package's own
  dependencies too, as `pip-compile` or `uv pip compile` write it: the module installs with `--no-deps`, so pip adds
  nothing the files don't pin, and then runs `pip check`, which fails the job when they aren't complete. `pip check`
  doesn't see an extra's dependencies: `requests[socks]` without `PySocks` installs and passes, so list them too, as
  `pip-compile` does. pip itself is the one the Python release bundles.
- uv's `required-version` is read where uv reads it: the nearest `uv.toml`, or `pyproject.toml` with a `[tool.uv]`
  table, in `path` or a folder above it.

## What it adds to a job

1. `actions/setup-python`, pinned to a commit, installing the release the hash step resolved the version to. Without a
   hash step, or when the version couldn't be resolved (the hash is then used once, so the job runs), it gets the
   version as written, or the file it came from, which setup-python reads itself, with `check-latest`.
2. With uv, `astral-sh/setup-uv`, pinned to a commit, installing the uv release the hash step resolved, with
   `python-version` set to the Python from step 1 (`UV_PYTHON`), so uv uses it, and setup-uv's own cache off.
3. With the cache, a step that points `UV_CACHE_DIR` or `PIP_CACHE_DIR` at a folder in the runner's temporary directory,
   and `actions/cache/restore` of it, keyed by the OS, the architecture, the package manager, the Python that runs and
   `uv.lock` or the requirements files, falling back to the newest cache for the same Python.
4. `uv sync --locked` (with `--all-packages`, `--all-extras`, then `--group`, `--extra` and `--only-group` for each of
   `groups`, `extras` and `only_groups`), or
   `python -m pip install -r <file>` for each of `requirements`, after `cd <path> &&` when `path` isn't `.`.
5. With uv and the cache, `uv cache prune --ci`, then `actions/cache/save`, when the restore missed, only on a `push`,
   `workflow_dispatch` or `schedule` run of `save_branch` (unset, the repository's default branch), or the `closed` run
   of a pull request merged into it, as the `ruby` module's gem cache does. Open pull requests, merge groups and other
   branches restore `save_branch`'s cache and save nothing, so they don't evict it from the repository's 10 GB cache.
   `save_branch: "*"` (quoted) lets every branch save, pull requests and merge groups included, still never under
   `pull_request_target`, `issue_comment` or `workflow_run`. setup-uv's and setup-python's own caches save on every ref
   and under other triggers too, so the module doesn't use them.

## Inputs

The module adds `pyproject.toml`, `uv.lock`, `uv.toml`, `setup.cfg`, `setup.py`, `requirements*.txt` and
`.python-version` in `path` and in each folder above it; the files requirements files include; and the
`pyproject.toml`, `setup.py` and `setup.cfg` of each path dependency `uv.lock` names (`source = { editable = "libs/core"
}`). A path dependency outside the repository is an error. Its resolved parameters, its steps and the Python and uv
releases its versions resolve to go into the job's hash.

Not covered: the code of path dependencies (only their metadata are inputs), build backends (`hatchling`,
`setuptools`: neither `uv.lock` nor a requirements file pins what builds the project itself or an sdist, so uv and pip
take the newest), and pip settings outside the repository
(`pip.conf`, `PIP_*` variables the job sets in its `env:` are in its hash). Declare those in the job's `inputs`.
`cigen replay` hashes the Python and uv versions by name, without resolving them: Python's manifest has no release
dates.

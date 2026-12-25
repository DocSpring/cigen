### Skipping

- The search for writes to `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` no longer follows the names inside a data file
  that another file only mentions. Before, only Markdown files were treated this way. Data files are a list: prose,
  patches, tables, lock files, images and fonts, a project's `CHANGES`, `LICENSE` or `README`, and config files no
  tool runs commands from. A file with a `#!` line or an executable bit in git is a program whatever its name, and so
  is every file not on the list, including `.pre-commit-config.yaml`, `pyproject.toml` and other configs that run
  commands. A changelog named in a docstring, or a `.patch` file a `pnpm-workspace.yaml` lists under
  `patchedDependencies`, is still searched for the names, but the files it names aren't. A data file named where it
  may be run (`. ci/env`, `bash tools/setup`, any line of a shell script that isn't a comment) is followed as before.

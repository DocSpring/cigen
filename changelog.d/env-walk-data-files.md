### Skipping

- The search for writes to `$GITHUB_ENV`, `$GITHUB_PATH` or `$BASH_ENV` no longer follows the names inside a data file
  that another file only mentions. Before, only Markdown files were treated this way. A data file is any file that
  isn't a program: one with no script extension, no `#!` line, no executable bit in git, and no task runner's file
  name. A changelog named in a docstring, or a `.patch` file a `pnpm-workspace.yaml` lists under `patchedDependencies`,
  is still searched for the names, but the files it names aren't. A data file named where it may be run (`. ci/env`,
  `bash tools/setup`, any line of a shell script that isn't a comment) is followed as before.

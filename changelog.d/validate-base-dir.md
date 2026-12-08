### Commands

- `cigen validate` looks every file up in `--base-dir` (default: the current directory), as `explain`, `hash` and
  `replay` do, and finds the config there without `--config`. It used the config's folder, so a config kept outside
  the repository saw no files: every exclude was said to remove nothing, and modules couldn't find their files.

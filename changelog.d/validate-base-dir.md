### Commands

- `cigen validate --base-dir <dir>` checks a config against another folder than the one that holds it: a config kept
  outside the repository it describes is checked with `cigen validate --config ../trial/cigen.yml --base-dir .`.
  Without it, such a config saw no files, so every exclude was said to remove nothing; `validate` now says so and gives
  that command (code `validate_base_dir`). The default is unchanged: the folder that holds the config, as for
  `generate`.

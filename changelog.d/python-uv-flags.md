### Config

- The `python` module takes uv's `all_packages`, `all_extras` and `only_groups`, which add `--all-packages`,
  `--all-extras` and `--only-group` to its `uv sync`. Turning one on reruns the job (#784).

### Skipping

- A plain variable in pytest's `-m` or `-k` expression, in double quotes, no longer stops a job from skipping:
  `pytest -m "not slow$EXTRA"`. Unquoted values, clusters such as `-vm`, and anything after `--` are still refused.

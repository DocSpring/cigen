### Skipping

- A mixed-OS GitHub matrix is split in more cases: a job that reads another need whose id starts with the matrix job's
  (`needs.test-mypy` beside `test`) no longer keeps it whole, and neither do entries that show different keys when the
  job's `name:` has an expression. Values that would give two parts the same job id (`3.12` and `3_12`) keep the matrix
  whole, where generating failed before.
- When a job that reads the matrix job's `needs` context keeps the matrix whole, the `mixed_os_matrix` warning points
  at `cigen_gate` or `after` in place of a cigen `matrix:`.

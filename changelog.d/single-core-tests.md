### Commands

- `cigen analyze` has a `single-core-tests` rule (#496): a `run:` step whose test or build command is told to use one
  worker (jest `--runInBand` or `--maxWorkers=1`, vitest `--no-file-parallelism`, Playwright `--workers=1`, cargo
  `--test-threads=1`, `-j1` for make or cargo, pytest `-n 0` or `-p no:xdist`, go test `-p 1`) on a multi-core runner.
  It gives a prompt, not an edit, since some suites must run serially. The idea is Daniel Lockyer's.

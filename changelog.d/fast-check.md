### Commands

- `cigen generate --check --fast` checks the generated files for a commit hook. It leaves out the warnings and the
  check of each step cigen refuses, which never change the files, and says so. On a 147-job project it takes 8 s, where
  `--check` takes 23 s.
- `generate` and `validate` walk each job's steps once per run instead of once per job that needs it. On a 147-job
  project, `generate --check` went from 112 s to 23 s and `validate` from 148 s to 40 s.

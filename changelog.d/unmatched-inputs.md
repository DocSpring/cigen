### Commands

- `cigen validate` warns about a job's include input that matches no file git tracks (code `input_matches_nothing`),
  since a misspelled input leaves the file the job reads out of its hash and the job skips when that file changes. A
  path names a tracked file of the same name when there is one (`/lit-localize.json`: did you mean
  `web/lit-localize.json`?); a glob is warned about only when its fixed folder doesn't exist.
- `cigen validate --strict` fails on any warning, for CI.

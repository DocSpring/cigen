### Config

- On CircleCI, a job's own `triggers:` keeps it to some of its workflow's pipelines: `pushes: ['**', '!main']`
  for a deploy that never runs on `main`, or `schedules: [nightly]` for a nightly-only report. The setup job leaves the
  job out of every other pipeline, and the gate doesn't wait for it. GitHub Actions refuses it for now (#827).

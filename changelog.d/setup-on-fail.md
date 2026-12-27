### CircleCI

- `circleci: { setup_options: { on_fail: { steps, scheduled_only } } }` runs `run` steps at the end of the setup job
  when one of its steps failed, so a scheduled pipeline nobody watches can report a failed setup job. With
  `scheduled_only: true`, the steps run only in scheduled pipelines.

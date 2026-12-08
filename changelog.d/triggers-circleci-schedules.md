### CircleCI

- `triggers: { schedules }` works on CircleCI: a scheduled pipeline runs the workflows whose schedules it matches, told
  apart by `circleci: { scheduled_pipeline_signal }`. With `pipeline.schedule.name`, a schedule runs the workflows that
  list its name; with `pipeline.trigger.type` (the default), every scheduled pipeline runs every workflow with
  schedules, so workflows that list different names are an error; with `none`, `schedules` is an error. A workflow
  with `triggers:` and no `schedules` no longer runs in a scheduled pipeline on a branch its `pushes` take. Add the
  schedule in the project's settings under the same name (#36). An unknown
  `scheduled_pipeline_signal`, and under `pipeline.schedule.name` a schedule name with `<<`, `>>` or a quote, are
  errors for a workflow with `schedules`. A workflow no push starts (only `schedules` or `manual`) no longer gets the
  `gate_without_pull_requests` warning.

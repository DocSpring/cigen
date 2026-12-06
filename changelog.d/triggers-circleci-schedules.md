### CircleCI

- `triggers: { schedules }` works on CircleCI: a scheduled pipeline runs the workflows whose schedules it matches, told
  apart by `circleci: { scheduled_pipeline_signal }`. With `pipeline.schedule.name`, a schedule runs the workflows that
  list its name; with `pipeline.trigger.type` (the default), every scheduled pipeline runs every workflow with
  schedules, so workflows that list different names are an error; with `none`, `schedules` is an error. A workflow
  with `triggers:` and no `schedules` no longer runs in a scheduled pipeline on a branch its `pushes` take. Add the
  schedule in the project's settings under the same name (#36).

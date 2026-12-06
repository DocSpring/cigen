### Upgrading

- On CircleCI Server, set `circleci: { scheduled_pipeline_signal: pipeline.schedule.name }`. The setup job now reads
  `pipeline.trigger.type` by default to tell a scheduled pipeline apart, and Server doesn't define it.

### CircleCI

- A CircleCI scheduled pipeline never skips either: its setup job continues with every job, and their passes record as
  usual. It tells a schedule apart by `pipeline.trigger.type` (CircleCI Cloud); set
  `circleci: { scheduled_pipeline_signal: pipeline.schedule.name }` on CircleCI Server.

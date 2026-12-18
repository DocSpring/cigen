### Skipping

- On CircleCI, a job can have a job in its `after` and read a cache note that only that job's `when_skipped` stand-in
  saves (#908). The note's key must end on `{{ .Environment.CIRCLE_WORKFLOW_ID }}`, with at most plain text after it,
  and no other save may match it. The dependent finds the note when the job skipped and nothing when the job ran, so
  the job it waits for can still skip. Before, `cigen validate` refused the edge (`after_consumed`).

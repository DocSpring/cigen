### Config

- `after_all: finished` and `after: { jobs, when: finished }` make a job wait for others whatever their result, for a
  job that reports on the run. CircleCI requires each one `terminal`, and GitHub Actions runs the job unless the run
  was cancelled. The job always runs and never gates, and nothing may depend on it. A failure it follows still fails
  the workflow and the gate (#846).

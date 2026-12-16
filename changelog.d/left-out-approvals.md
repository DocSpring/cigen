### CircleCI

- A job with an approval in its `after` no longer breaks the plan in pipelines whose `triggers:` leave the approval out.
  The plan used to stop there and run every job. Now the job runs without the approval, and the other jobs skip on
  their passes as usual (#839).
- `after_approval` no longer refuses an approval upstream of an `after` job that never skips on a pass, such as one with
  no inputs. The pipeline leaves that job out only together with its approval (#839).

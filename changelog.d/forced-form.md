### CircleCI

- A `when_placed` job may have a `forced` form, which runs in a pipeline started with `force_default` under the job's
  own name (#964). A watcher that starts the pipeline again with `force_default` and cancels its own job no longer
  leaves that job's failed check red on the commit: the forced form's check replaces it.

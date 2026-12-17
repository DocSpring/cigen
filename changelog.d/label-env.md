### CircleCI

- A job's `label_env` lists the `env` variables whose values only label its output, each with a reason. Their values
  leave the job's hash, so a job that passes `<< pipeline.id >>` to a results service as a build nonce can skip on
  CircleCI again. A pipeline value anywhere else in the job still counts. GitHub Actions doesn't read it yet, so a
  config that generates for it refuses `label_env` (#795).

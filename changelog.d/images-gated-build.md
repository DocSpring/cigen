### CircleCI

- A job that runs in an image a flag-gated job builds (`image: { built_by }` on a build job with `run_if_flag`) must
  wait for the same flags. `cigen generate` refuses it otherwise, since with the build left out after a change, nothing
  would push the tag the job pulls.

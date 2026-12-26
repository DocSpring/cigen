### CircleCI

- The shallow checkout puts a branch build on a local branch of the branch's name, as CircleCI's own checkout does.
  It used to leave HEAD detached, so secret scanners that diff against the branch failed, and so did a job that pushes
  back to it. A tag build stays detached. cigen's fetch of a blob a sparse checkout left out no longer offers the local
  branch to the server (`fetch.negotiationAlgorithm=noop`), which made the fetch of a file older than the checkout's
  depth fail.
- `cigen generate` no longer fails when the `circleci` CLI on `PATH` can't validate, as inside a CircleCI job, where
  `circleci` is the agent's helper and exits without reading the config ("Broken pipe"). It warns
  (`CIRCLECI_CLI_COULDNT_VALIDATE`) and writes the configs. The CLI's verdict that a config is invalid still fails.
- A placements command that couldn't run at all (exit 126 or 127, such as a script whose interpreter isn't on the setup
  image) fails the setup job, naming the image. It used to warn and run every job as written, so the pipeline looked
  green while placing nothing. Any other failure of the command still only warns.

### CircleCI

- The setup config's workflow is now named `setup`, not `main` (#1115). Named `main`, it read as one of the project's
  own workflows, and a tool that settles a commit on its workflows could treat the setup workflow's pass as the
  pipeline's. A script or tool that looks up the workflow named `main` must look for `setup` instead.

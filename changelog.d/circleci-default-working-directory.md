### CircleCI

- A `working_directory` in the project's top-level `circleci:` block is now the default for every job, and one in a
  workflow's `circleci:` block for that workflow's jobs. A job's own value wins. Before, the project's value moved where
  cigen placed a step's `~/` paths but was never written into the jobs, which ran in `~/project`, so editing the file a
  job read could leave it skipping. A workflow's value was dropped.

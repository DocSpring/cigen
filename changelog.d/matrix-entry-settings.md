### CircleCI

- A matrix can give some of its instances settings of their own with `settings:`. Each entry's `for` picks instances,
  as an `exclude` entry does. Its `run_if_flag` makes those instances wait for a commit flag, and its `circleci:` keys
  go over the job's own, so an `arm64` instance can run weekly on an Arm resource class. Each instance keeps its name and
  hash either way. A job that needs a gated instance must wait for its flags, checked instance by instance. A `${{ matrix.<key> }}` in an entry's `circleci:` value gets each
  instance's value, and an entry that matches only combinations `exclude` removes is an error.

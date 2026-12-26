### GitHub Actions

- A job on a larger runner's own label (`ubuntu-24.04-8core`) or a self-hosted pool's (`[self-hosted, linux]`) can now
  state `runner_platform: linux-x64` to be planned. `cigen validate` refused it, saying cigen could tell the platform,
  while the planner left the job out for lack of an architecture. cigen no longer reads x64 from a label it only
  guesses at (`ubuntu-24.04-arm-8core` read as x64). A stated OS the labels contradict is refused.

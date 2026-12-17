### Commands

- `cigen replay` replays a CircleCI pipeline. For a config that generates only for CircleCI, it runs the setup job's
  own hash, flags and plan commands at each commit, with the arguments the generated config gives them, and counts
  the jobs the continued pipeline runs. A pass lasts 15 days from its save, as in CircleCI's cache, and a hit doesn't
  renew it. The report lists what it assumes: pushes only, parameters at their defaults, no placements, approvals
  approved.
- `cigen replay --expiry-days DAYS` sets how long a pass lasts, in place of 7 days on GitHub or 15 on CircleCI.

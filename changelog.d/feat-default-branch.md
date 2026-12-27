### Config

- A top-level `default_branch:` names the repository's default branch when it isn't `main` (#1087). The GitHub
  default trigger runs on pushes to it, CircleCI pipelines look a pass up under it after their own branch (and
  `trust_branch_passes` and the outputs restore use it), and `cigen replay` reads it. `cigen validate` warns
  (`default_branch_unset`) when the checkout's `origin/HEAD` names another branch and the setting is missing. A name
  git wouldn't accept is an error.

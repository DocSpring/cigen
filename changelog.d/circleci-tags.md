### CircleCI

- A workflow's `triggers: { tags }` now renders on CircleCI, where it was an error. Every job of the workflow, its gate
  included, and the setup job get a tag filter, and the workflow runs for the tags its patterns take. A tag pipeline
  runs every job and records no pass: a pass on a branch says nothing about a release.

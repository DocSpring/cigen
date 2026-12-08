### Commands

- `cigen analyze`'s `pr-concurrency-cancel` reads `pull_request_target` workflows as it reads `pull_request` ones, and
  fires on a workflow concurrency group that doesn't cancel in progress (`cancel-in-progress` absent or `false`),
  adding `cancel-in-progress: true` to a group block and prompting for a plain-string group (#375, #376).
- `setup-cache` reads the steps of the local composite actions a job uses, one level deep, and stays quiet when one
  of them caches or can't be read (#387).

### CircleCI

- Fixes a hang in every job with a shallow checkout (`circleci: { checkout: { shallow: true } }`). The checkout wrote no
  SSH host keys and no checkout key, so on a Docker image ssh waited at its host-key prompt until the step timed out
  after 10 minutes. The shallow checkout now writes what CircleCI's own checkout writes: the published host keys of
  github.com, bitbucket.org and gitlab.com (pinned, never scanned) and the project's checkout key (`$CHECKOUT_KEY`).
  ssh runs in batch mode with strict host key checking, so an unknown host, a changed host key or a missing key fails at
  once. A local clone's Prepare
  (`local_clone:`) does the same before it fetches the mirror. It used to wait at the prompt for up to 5 minutes, then
  fetch everything.

### CircleCI

- The sparse checkout's warning about a missing `$CHECKOUT_KEY` now appears only when the job's SSH agent holds no key
  either. CircleCI may load the checkout key into the agent, and then the checkout works.

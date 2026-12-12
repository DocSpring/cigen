### CircleCI

- A commit flag can take a `parameter:`, a boolean pipeline parameter cigen declares. A pipeline started with it
  `true` sets the flag, a scheduled pipeline included, so a second schedule that passes `weekly: true` can run the jobs
  waiting for `weekly`. A flag needs a `subject`, a `parameter` or both.

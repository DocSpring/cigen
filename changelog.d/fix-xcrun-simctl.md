### Skipping

- A quoted value in `xcrun simctl boot`, `bootstatus`, `shutdown`, `erase` or `list` no longer makes the job always
  run, so `xcrun simctl boot "$DEVICE"` is read. Other `xcrun` tools and `simctl` subcommands are still refused.

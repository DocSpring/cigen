### Upgrading

- Jobs that use the `playwright` module get a new hash once on upgrading, since its version step's text changed, and run
  once. Linux browser and `.deb` cache keys don't change, so those caches still restore.

### Config

- The `playwright` module caches the browsers on macOS. Playwright keeps them in `~/Library/Caches/ms-playwright` there,
  which the cache never held, so every macOS run downloaded them again. The version step now links that directory to the
  cached `~/.cache/ms-playwright`, unless the runner has one already, and the OS part of the key is macOS's major and
  minor version, where it was the same on every macOS release.

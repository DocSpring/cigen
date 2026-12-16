### Config

- The `python` module's `install: false` installs Python alone. It no longer needs a `uv.lock` or `requirements.txt`,
  and `cache` now defaults to `install`'s value, so `cache: false` isn't needed beside it.

### Config

- A `python` module (GitHub Actions; #310) installs Python at the version the project pins (`.python-version`, else
  `requires-python`), installs the dependencies with uv (`uv sync --locked`) or pip (`pip install -r`, every
  requirement pinned with `==`, the complete set as `pip-compile` writes it: it installs with `--no-deps` and runs
  `pip check`), and caches the downloads. A loose Python or uv version is hashed as the newest release
  it takes in, so a new release reruns the job.

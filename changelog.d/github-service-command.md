### Config

- On GitHub Actions, a top-level service's `command` and `entrypoint` now pass through to its service container, each
  as a string (`command: server /data`); a list is refused, since GitHub takes only a string. Both are in the hash of
  every job that names the service, as on CircleCI.

### CircleCI

- The setup workflow now uses `circleci/continuation@2.0.2` (was 1.0.0). It retries the continue request up to five
  times on a refused connection, a timeout or a transient error from CircleCI's API, so a brief outage no longer fails
  the pipeline.

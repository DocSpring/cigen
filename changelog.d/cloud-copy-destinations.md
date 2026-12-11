### Skipping

- A cloud copy to `file://ci/gen.sh` (`gsutil cp`, `gcloud storage cp`) counts as writing `ci/gen.sh`, so a later
  command that runs it reruns the job when the bucket's copy changes. Before, `file://` was read as a remote.
- A cloud copy whose destination climbs out of the project (`aws s3 cp s3://b/x $GITHUB_WORKSPACE/../x`) makes the
  job always run, as a `cp` there does.

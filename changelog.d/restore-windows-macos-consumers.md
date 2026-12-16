### Skipping

- A job on a GitHub-hosted Windows or macOS runner now receives the outputs of a Linux producer the plan skipped, so
  the producer no longer runs just because the job does. A Windows job restores the entry with `enableCrossOsArchive`
  and reads the tar where it lands. A macOS job unpacks with `gtar`. The producer must run on a GitHub-hosted Linux
  runner: anywhere else the job fails with "its cache entry is gone" (#861).

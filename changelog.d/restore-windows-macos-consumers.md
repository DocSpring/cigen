### Skipping

- A job on a GitHub-hosted Windows or macOS runner now receives the outputs of a Linux producer the plan skipped, so
  the producer no longer runs just because the job does. A Windows job restores the entry with `enableCrossOsArchive`
  and reads the tar where it lands. A macOS job unpacks with `gtar`. The job reads the entry only from a producer on a
  GitHub-hosted Linux runner. With a producer anywhere else, the producer runs whenever the job does, and
  `cigen generate` warns (#861).

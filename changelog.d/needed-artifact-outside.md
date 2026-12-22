### Skipping

- A step can run a script from an artifact that a job in `needs` uploads, when the artifact was downloaded into a
  directory of its own under `/tmp` (`path: /tmp/dist`) (#605). That job's hash is in this one's, so the step is read.
  It was refused before, so the job never skipped. This holds only when every run of the job is on a GitHub-hosted
  runner, a new machine each time. A self-hosted runner may hold an earlier job's file there. A download into `/tmp`
  itself, by pattern, from another run, or followed by another action, is still refused.
- The refusals for a script run from a temporary directory, and for a path under one a cache or artifact restored, no
  longer quote a placeholder command before the step's own.

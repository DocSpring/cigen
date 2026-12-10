### Skipping

- Under `skip: planner`, a planned job that runs GitHub's own matrix and uploads artifacts runs every entry's steps
  when the plan runs a job that downloads from it. Its entries used to find their own pass, skip their steps and upload
  nothing, so the download failed on a commit that changed only the downloader's inputs (#608). They now look their
  pass up only when the plan skips every downloader, and never when the planner leaves one out. The warning that told
  you to give such a job a cigen `matrix:` is gone.

### GitHub Actions

- A matrix instance whose job ID would be 100 characters or longer is now generated with a shortened ID (#1100).
  GitHub refuses a whole workflow over such an ID, so no job ran. The ID keeps its first 74 characters and ends with a
  hash of the full ID, and `needs:` entries that name the instance use the same ID. `cigen generate` now fails, naming
  the job, on any other job ID GitHub would refuse. The docs now describe `job_name_suffix`, which sets a readable
  name for an instance.

### CircleCI

- A matrix instance whose job name would be 100 characters or longer is now generated with the same shortened name as
  on GitHub Actions (#1100). CircleCI accepted the long name. A required status check on the old name must be updated
  to the new one, and the job runs once more, since its pass was recorded under the old name.

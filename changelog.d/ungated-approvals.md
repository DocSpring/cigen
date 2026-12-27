### CircleCI

- When the setup job can't plan, it continues with `.circleci/ungated.yml`, which left out approval jobs whose
  `triggers:` limit them to some pipelines. A job `after:` such an approval then ran with nobody approving it on a
  branch where the plan failed. `ungated.yml` now holds every approval a job in it waits for, with the edge to it. On
  `main`, a failed plan holds those jobs too, since the fallback can't tell the pipelines apart.

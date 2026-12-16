### Config

- A job's `triggers:` works on GitHub Actions. It becomes the start of the job's `if:`, read from the run's event,
  branch or tag, a pull request's base branch and a schedule's cron. A job that runs `after` a left-out job still
  runs, and the gate counts the skip as explained. Branch and tag patterns are those an expression can test: `**`, a
  plain name, `<prefix>/**` and `<stem>*`, each perhaps with `!` (#833).

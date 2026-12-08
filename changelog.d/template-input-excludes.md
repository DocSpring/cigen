### Config

- A template's `inputs` and its job's join when either is written as `{ include, exclude }`: the includes join, then
  the excludes, so a job that extends a template can leave files out, and a template's excludes apply to its jobs.
  Such a job was refused, with a message that didn't say which part was wrong (#436).

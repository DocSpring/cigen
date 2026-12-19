### Skipping

- A project folder a step gives a project script (`tools/check.sh tools`) is an input of the job: adding a file to it
  reruns the job, since the script may read or run any file there.

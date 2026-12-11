### CircleCI

- A job can run in an image another job of the workflow builds: the build job names its image with
  `image_output: { name, tag }`, and the job sets `image: { built_by: <job> }`. The tag is made of `{hash}`, the build
  job's hash, `{arch}` and `{NAME}`, the output of the build job's command input named `NAME`, so a project's own tag
  script works unchanged. The setup job fills each tag in before continuing, and a change to a parent image's build
  reruns its children and the jobs that run in them. A sparse planner checkout adds the folders those builds need.

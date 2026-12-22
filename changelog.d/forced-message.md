### CircleCI

- In a pipeline started with `placements.force_default`, the place step now names each job it runs in its `forced` form,
  as in "force_cloud is set, so watchdog runs in its forced form and every other job in its default form" (#971). It
  used to say every job runs in its default form.

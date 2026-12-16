### Config

- `after_all` leaves out `when_placed` jobs. Before, a workflow with both was refused, since the `after_all` job would
  wait for a job that pipelines placing nothing leave out.

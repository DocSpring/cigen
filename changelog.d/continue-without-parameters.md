### CircleCI

- A pipeline triggered with a pipeline parameter other than its default (from the API or the "Trigger Pipeline" button)
  failed in the setup job with `{"message":"Conflicting pipeline parameters."}`, and none of its jobs ran.
  The setup job no longer passes the trigger's parameters to the continued pipeline: CircleCI passes them on itself.

### Skipping

- A local Docker action's image is looked up by digest, so the job reruns when its tag moves: `image: docker://…` in
  its `action.yml`, or each image its Dockerfile builds on. Before, a moved `FROM` tag changed nothing in the hash. A
  Dockerfile cigen can't read runs the job every time.

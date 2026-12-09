### Skipping

- In a sparse checkout, the node module follows a local package through a symbolic link the checkout left out, as it
  does in a full one, so a change to the local packages that one names reruns the job. Before, the left-out link
  looked like no path at all and those packages weren't hashed. Such jobs hash differently once after upgrading.

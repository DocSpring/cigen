const sleep = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const DEFAULT_MAX_ATTEMPTS = 180;
const DEFAULT_INTERVAL_MS = 10_000;
const MILLISECONDS_IN_SECOND = 1000;
// GitHub's API sometimes answers a poll with a 5xx or drops the connection
// ("fetch failed", reported as status 500). Such a poll counts as one attempt;
// this many in a row means GitHub is really down, and the gate fails.
const MAX_CONSECUTIVE_ERRORS = 6;
const HTTP_TOO_MANY_REQUESTS = 429;
const HTTP_SERVER_ERROR = 500;

function isTransient(error) {
  const status = error?.status;
  return (
    typeof status !== "number" ||
    status === HTTP_TOO_MANY_REQUESTS ||
    status >= HTTP_SERVER_ERROR
  );
}

module.exports = async function waitForChecks({
  github,
  context,
  core,
  checks,
}) {
  const owner = context.repo.owner;
  const repo = context.repo.repo;
  // On pull requests context.sha is the merge commit, but check runs belong to the head commit.
  const ref = context.payload.pull_request?.head?.sha ?? context.sha;
  const desiredChecks =
    Array.isArray(checks) && checks.length > 0 ? checks : ["test"];
  const checkSet = new Set(desiredChecks);

  const maxAttempts = Number.parseInt(
    process.env.CIGEN_WAIT_CHECKS_ATTEMPTS || String(DEFAULT_MAX_ATTEMPTS),
    10
  );
  const intervalMs = Number.parseInt(
    process.env.CIGEN_WAIT_CHECKS_INTERVAL_MS || String(DEFAULT_INTERVAL_MS),
    10
  );

  core.info(
    `Waiting for checks [${desiredChecks.join(", ")}] on ${owner}/${repo}@${ref}`
  );

  let consecutiveErrors = 0;
  for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
    let data;
    try {
      ({ data } = await github.rest.checks.listForRef({
        owner,
        repo,
        ref,
      }));
      consecutiveErrors = 0;
    } catch (error) {
      consecutiveErrors += 1;
      if (!isTransient(error) || consecutiveErrors >= MAX_CONSECUTIVE_ERRORS) {
        throw error;
      }
      core.warning(
        `Attempt ${attempt}/${maxAttempts}: listing checks failed (${error.status ?? "no status"}: ${error.message}). Retrying in ${(
          intervalMs / MILLISECONDS_IN_SECOND
        ).toFixed(1)}s...`
      );
      await sleep(intervalMs);
      continue;
    }

    const runs = data.check_runs.filter((run) => checkSet.has(run.name));

    if (runs.length === checkSet.size) {
      const incomplete = runs.filter((run) => run.status !== "completed");
      if (incomplete.length === 0) {
        const failures = runs.filter((run) => run.conclusion !== "success");
        if (failures.length > 0) {
          const summary = failures
            .map((run) => `${run.name} -> ${run.conclusion}`)
            .join(", ");
          throw new Error(`Checks failed: ${summary}`);
        }

        core.info("All required checks completed successfully.");
        return;
      }
    }

    core.info(
      `Attempt ${attempt}/${maxAttempts}: checks not complete yet. Sleeping ${(
        intervalMs / MILLISECONDS_IN_SECOND
      ).toFixed(1)}s...`
    );
    await sleep(intervalMs);
  }

  throw new Error(
    `Timed out waiting for checks: ${desiredChecks.join(", ")}. Increase CIGEN_WAIT_CHECKS_ATTEMPTS?`
  );
};

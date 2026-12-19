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

function seconds(intervalMs) {
  return (intervalMs / MILLISECONDS_IN_SECOND).toFixed(1);
}

function readSettings() {
  const maxAttempts = Number.parseInt(
    process.env.CIGEN_WAIT_CHECKS_ATTEMPTS || String(DEFAULT_MAX_ATTEMPTS),
    10
  );
  const intervalMs = Number.parseInt(
    process.env.CIGEN_WAIT_CHECKS_INTERVAL_MS || String(DEFAULT_INTERVAL_MS),
    10
  );
  return { maxAttempts, intervalMs };
}

// The newest run of each check in `names` on `ref`, or null when a call failed in a way worth
// retrying. One call per name, filtered by GitHub (`check_name`), so a commit with many checks
// can't push a wanted one past the first page. A commit can hold several runs of one check (a
// release branch's push and pull request runs both report `cigen_gate`); the newest one counts.
// Throws when a call fails in a way not worth retrying, or MAX_CONSECUTIVE_ERRORS times in a row.
async function listChecks({ github, core, owner, repo, ref, names, poll }) {
  try {
    const runs = [];
    for (const name of names) {
      const { data } = await github.rest.checks.listForRef({
        owner,
        repo,
        ref,
        check_name: name,
        filter: "all",
        per_page: 100,
      });
      const newest = data.check_runs.reduce(
        (latest, run) => (latest === null || run.id > latest.id ? run : latest),
        null
      );
      if (newest !== null) {
        runs.push(newest);
      }
    }
    poll.consecutiveErrors = 0;
    return runs;
  } catch (error) {
    poll.consecutiveErrors += 1;
    if (
      !isTransient(error) ||
      poll.consecutiveErrors >= MAX_CONSECUTIVE_ERRORS
    ) {
      throw error;
    }
    core.warning(
      `Attempt ${poll.attempt}/${poll.maxAttempts}: listing checks failed (${error.status ?? "no status"}: ${error.message}). Retrying in ${seconds(
        poll.intervalMs
      )}s...`
    );
    return null;
  }
}

// True when every wanted check's newest run completed successfully, false while any is
// missing or running. Throws when one completed without success.
function allPassed(runs, checkSet) {
  if (runs.length !== checkSet.size) {
    return false;
  }
  if (runs.some((run) => run.status !== "completed")) {
    return false;
  }
  const failures = runs.filter((run) => run.conclusion !== "success");
  if (failures.length > 0) {
    const summary = failures
      .map((run) => `${run.name} -> ${run.conclusion}`)
      .join(", ");
    throw new Error(`Checks failed: ${summary}`);
  }
  return true;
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
  // No default: a check name that no workflow runs (CI's old `test` job, now sharded) would
  // wait out every attempt and fail. Say which checks to wait for, such as ["cigen_gate"].
  if (!Array.isArray(checks) || checks.length === 0) {
    throw new Error(
      'wait-for-checks: pass `checks`, the check runs to wait for, such as ["cigen_gate"]'
    );
  }
  const desiredChecks = checks;
  const checkSet = new Set(desiredChecks);
  const { maxAttempts, intervalMs } = readSettings();

  core.info(
    `Waiting for checks [${desiredChecks.join(", ")}] on ${owner}/${repo}@${ref}`
  );

  const poll = { attempt: 0, maxAttempts, intervalMs, consecutiveErrors: 0 };
  for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
    poll.attempt = attempt;
    const runs = await listChecks({
      github,
      core,
      owner,
      repo,
      ref,
      names: checkSet,
      poll,
    });
    if (runs === null) {
      await sleep(intervalMs);
      continue;
    }
    if (allPassed(runs, checkSet)) {
      core.info("All required checks completed successfully.");
      return;
    }
    core.info(
      `Attempt ${attempt}/${maxAttempts}: checks not complete yet. Sleeping ${seconds(
        intervalMs
      )}s...`
    );
    await sleep(intervalMs);
  }

  throw new Error(
    `Timed out waiting for checks: ${desiredChecks.join(", ")}. Increase CIGEN_WAIT_CHECKS_ATTEMPTS?`
  );
};

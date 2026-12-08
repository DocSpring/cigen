//! What a test changes about mockci's fake of GitHub's REST API (`crate::api`).

use crate::sim::Simulator;

impl Simulator {
    /// Answers every API request (after the token check) with `status` and no runs, until
    /// called with `None`.
    pub fn api_status(&mut self, status: Option<u16>) -> &mut Self {
        self.api.faults(|faults| faults.status = status);
        self
    }

    /// Lists at most `size` runs per page, whatever `per_page` asks for.
    pub fn api_page_size(&mut self, size: usize) -> &mut Self {
        self.api
            .faults(|faults| faults.page_size = Some(size.max(1)));
        self
    }

    /// Lists `run`, a run object as GitHub returns it, beside the record's own runs: a run from
    /// another repository or a fork, say. It's filtered and paged with them, by its `path`,
    /// `event`, `head_sha` and `id`.
    pub fn api_extra_run(&mut self, run: serde_json::Value) -> &mut Self {
        self.api.faults(|faults| faults.extra_runs.push(run));
        self
    }

    /// Lists run `run_id` as still in progress (no conclusion), whatever it concluded.
    pub fn api_in_progress(&mut self, run_id: i64) -> &mut Self {
        self.api.faults(|faults| {
            faults.in_progress.insert(run_id);
        });
        self
    }
}

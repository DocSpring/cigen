//! What a test changes about mockci's fake of GitHub's REST API (`crate::api`).

use crate::sim::Simulator;

impl Simulator {
    /// Answers every API request (after the token check) with `status` and no runs, until
    /// called with `None`.
    pub fn api_status(&mut self, status: Option<u16>) -> &mut Self {
        self.api.shape(|shaping| shaping.status = status);
        self
    }

    /// Answers every API request (after the token check) with status 200 and `body` as it is
    /// (JSON that doesn't parse, or the wrong shape), until called with `None`.
    pub fn api_body(&mut self, body: Option<&str>) -> &mut Self {
        self.api
            .shape(|shaping| shaping.body = body.map(str::to_string));
        self
    }

    /// Waits `stall` before answering each API request, as a stalled API does, until called
    /// with `None`.
    pub fn api_stall(&mut self, stall: Option<std::time::Duration>) -> &mut Self {
        self.api.shape(|shaping| shaping.stall = stall);
        self
    }

    /// Lists at most `size` runs per page, whatever `per_page` asks for.
    pub fn api_page_size(&mut self, size: usize) -> &mut Self {
        self.api
            .shape(|shaping| shaping.page_size = Some(size.max(1)));
        self
    }

    /// Lists `run`, a run object as GitHub returns it, beside the record's own runs, to test a
    /// client's defensive checks: GitHub lists only the repository's own runs here, so a run
    /// claiming another repository is something it never sends. It's filtered and paged with
    /// them, by its `path`, `event`, `head_sha` and `id`.
    pub fn api_extra_run(&mut self, run: serde_json::Value) -> &mut Self {
        self.api.shape(|shaping| shaping.extra_runs.push(run));
        self
    }

    /// Lists run `run_id` as still in progress (no conclusion), whatever it concluded.
    pub fn api_in_progress(&mut self, run_id: i64) -> &mut Self {
        self.api.shape(|shaping| {
            shaping.in_progress.insert(run_id);
        });
        self
    }

    /// Expires every artifact run `run_id` uploaded, as GitHub does after its retention: a
    /// download of one fails with "Artifact not found".
    pub fn expire_artifacts(&mut self, run_id: i64) -> anyhow::Result<&mut Self> {
        self.db.expire_artifacts(run_id)?;
        Ok(self)
    }
}

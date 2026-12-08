//! How far a replay has got, on stderr, and each commit's result as it finishes (`--records`),
//! so a long replay shows it's moving and a stopped one keeps what it finished (#383).

use super::report::CommitResult;
use anyhow::{Context, Result};
use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::Path;
use std::time::{Duration, Instant};

/// A line every this many commits, or after this long, whichever comes first.
const EVERY_COMMITS: usize = 10;
const EVERY: Duration = Duration::from_secs(30);

pub(super) struct Progress {
    total: usize,
    started: Instant,
    last: Instant,
    last_done: usize,
    records: Option<BufWriter<File>>,
}

impl Progress {
    /// For `total` commits, writing each result as a JSON line to `records` when given (the file
    /// is created, or emptied).
    pub(super) fn new(total: usize, records: Option<&Path>) -> Result<Self> {
        let records = records
            .map(|path| {
                File::create(path)
                    .map(BufWriter::new)
                    .with_context(|| format!("can't write the records file {}", path.display()))
            })
            .transpose()?;
        let now = Instant::now();
        Ok(Self {
            total,
            started: now,
            last: now,
            last_done: 0,
            records,
        })
    }

    /// Records `result`, the `done`th commit finished, and says how far the replay has got when
    /// it's time to.
    pub(super) fn finished(&mut self, done: usize, result: &CommitResult) -> Result<()> {
        if let Some(records) = &mut self.records {
            serde_json::to_writer(&mut *records, result)?;
            writeln!(records)?;
            // Flushed per commit, so a replay stopped by a signal or a timeout keeps it.
            records.flush().context("writing the records file")?;
        }
        let now = Instant::now();
        let due = done - self.last_done >= EVERY_COMMITS || now - self.last >= EVERY;
        if due && done < self.total {
            eprintln!("{}", line(done, self.total, now - self.started));
            self.last = now;
            self.last_done = done;
        }
        Ok(())
    }
}

/// `Replayed 120 of 691 commits in 2m 10s, about 9m 40s left`: the time left at the pace so far.
fn line(done: usize, total: usize, elapsed: Duration) -> String {
    let left = elapsed.mul_f64((total - done) as f64 / done.max(1) as f64);
    format!(
        "Replayed {done} of {total} commits in {}, about {} left",
        human(elapsed),
        human(left)
    )
}

fn human(duration: Duration) -> String {
    let secs = duration.as_secs();
    match (secs / 3600, secs / 60 % 60, secs % 60) {
        (0, 0, s) => format!("{s}s"),
        (0, m, s) => format!("{m}m {s}s"),
        (h, m, _) => format!("{h}h {m}m"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_time_left_is_at_the_pace_so_far() {
        assert_eq!(
            line(120, 691, Duration::from_secs(130)),
            "Replayed 120 of 691 commits in 2m 10s, about 10m 18s left"
        );
        assert_eq!(human(Duration::from_secs(7_500)), "2h 5m");
        assert_eq!(human(Duration::from_secs(9)), "9s");
    }
}

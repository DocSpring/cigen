//! What git lists, remembered while the files can't change. Replay hashes every job at a
//! commit, every instance of a matrix job, and each job's needs again with it, and each of those
//! lists its patterns and the submodule pins (`git ls-files`, `git ls-files -s`) over the same
//! tree: hundreds of `git` runs per commit, each printing up to the whole index (#360, #383).
//! Inside a [`Snapshot`] each listing runs once and is reused.
//!
//! Only a caller that knows the checkout stays put opens one: replay, for one commit, after
//! checking it out, around loading its config and hashing its jobs; and `cigen hash --job`, the
//! `--jobs` batch and `cigen plan --github-hashes`, from before the config loads until the
//! hashes are done. The case check is kept here
//! too, so the one loading the config made (`CaseCheck::relist`) is the one hashing uses.
//! Outside a snapshot every listing reads git, as before. Reused or read, a listing is the same
//! bytes, so a hash is the same either way.

use super::CaseCheck;
use anyhow::Result;
use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};
use std::sync::Arc;

type Names = Option<Vec<Vec<u8>>>;
type Pins = super::gitlinks::Entries;

#[derive(Default)]
struct Memo {
    names: BTreeMap<(PathBuf, Vec<String>, bool), Names>,
    pins: BTreeMap<PathBuf, Pins>,
    /// One case check per project: loading the config (`CaseCheck::relist`) and hashing use it
    /// alike, so the two can never list different files.
    cases: BTreeMap<PathBuf, Arc<CaseCheck>>,
    /// The repository top level each directory is in (`crate::tree`), `None` outside one.
    tops: BTreeMap<PathBuf, Option<PathBuf>>,
    /// Each repository's listing for `crate::tree`, by its top level.
    listings: BTreeMap<PathBuf, Arc<crate::tree::Listing>>,
    /// What other modules keep while the files can't change ([`memo`]), by name.
    others: BTreeMap<&'static str, Box<dyn std::any::Any>>,
}

thread_local! {
    static MEMO: RefCell<Option<Memo>> = const { RefCell::new(None) };
    /// How many listings read git, in or out of a snapshot, for tests.
    static READS: Cell<usize> = const { Cell::new(0) };
}

/// While it lives, git's listings on this thread are read once and reused: open it only while
/// nothing changes the files (no checkout, no write to a tracked path or the index). A snapshot
/// opened inside another reuses the outer one, and only the outer one forgets on drop.
///
/// The listings are the opening thread's, so a snapshot can't move to another thread, where
/// dropping it would forget that thread's instead:
///
/// ```compile_fail
/// fn send<T: Send>(_: T) {}
/// send(cigen::pathspec::Snapshot::begin());
/// ```
#[must_use = "listings are reused only while the snapshot lives"]
pub struct Snapshot {
    outermost: bool,
    /// Not `Send` or `Sync`: the memo is thread-local.
    thread: PhantomData<*const ()>,
}

impl Snapshot {
    pub fn begin() -> Self {
        let outermost = MEMO.with(|memo| {
            let mut memo = memo.borrow_mut();
            let outermost = memo.is_none();
            if outermost {
                *memo = Some(Memo::default());
            }
            outermost
        });
        Self {
            outermost,
            thread: PhantomData,
        }
    }
}

impl Drop for Snapshot {
    fn drop(&mut self) {
        if self.outermost {
            MEMO.with(|memo| *memo.borrow_mut() = None);
        }
    }
}

/// Runs `use_it` on this snapshot's `T` kept under `name` (empty at first): a memo another
/// module keeps only while the files can't change, forgotten with the snapshot (a replay's next
/// checkout). `None` outside a snapshot. `use_it` mustn't read the tree: it runs while the
/// snapshot's memo is borrowed.
pub(crate) fn memo<T: Default + 'static, R>(
    name: &'static str,
    use_it: impl FnOnce(&mut T) -> R,
) -> Option<R> {
    MEMO.with(|memo| {
        let mut memo = memo.borrow_mut();
        let slot = (memo.as_mut()?.others)
            .entry(name)
            .or_insert_with(|| Box::new(T::default()));
        slot.downcast_mut::<T>().map(use_it)
    })
}

/// How many listings have read git on this thread.
#[cfg(test)]
pub(crate) fn reads() -> usize {
    READS.with(Cell::get)
}

/// `git ls-files` for `globs` (`read`), reused inside a snapshot.
pub(super) fn names(
    base_dir: &Path,
    globs: &[String; 2],
    icase: bool,
    read: impl FnOnce() -> Result<Names>,
) -> Result<Names> {
    let key = (base_dir.to_path_buf(), globs.to_vec(), icase);
    if let Some(names) = MEMO.with(|memo| {
        memo.borrow()
            .as_ref()
            .and_then(|memo| memo.names.get(&key).cloned())
    }) {
        return Ok(names);
    }
    READS.with(|reads| reads.set(reads.get() + 1));
    let names = read()?;
    MEMO.with(|memo| {
        if let Some(memo) = memo.borrow_mut().as_mut() {
            memo.names.insert(key, names.clone());
        }
    });
    Ok(names)
}

/// The project's case check (`build`), one inside a snapshot, a new one outside.
pub(super) fn case_check(
    base_dir: &Path,
    build: impl FnOnce() -> Result<CaseCheck>,
) -> Result<Arc<CaseCheck>> {
    if let Some(check) = MEMO.with(|memo| {
        memo.borrow()
            .as_ref()
            .and_then(|memo| memo.cases.get(base_dir).cloned())
    }) {
        return Ok(check);
    }
    let check = Arc::new(build()?);
    MEMO.with(|memo| {
        if let Some(memo) = memo.borrow_mut().as_mut() {
            memo.cases.insert(base_dir.to_path_buf(), check.clone());
        }
    });
    Ok(check)
}

/// The submodule pins (`read`), reused inside a snapshot.
pub(super) fn pins(base_dir: &Path, read: impl FnOnce() -> Result<Pins>) -> Result<Pins> {
    if let Some(pins) = MEMO.with(|memo| {
        memo.borrow()
            .as_ref()
            .and_then(|memo| memo.pins.get(base_dir).cloned())
    }) {
        return Ok(pins);
    }
    READS.with(|reads| reads.set(reads.get() + 1));
    let pins = read()?;
    MEMO.with(|memo| {
        if let Some(memo) = memo.borrow_mut().as_mut() {
            memo.pins.insert(base_dir.to_path_buf(), pins.clone());
        }
    });
    Ok(pins)
}

/// Whether a snapshot is open on this thread.
pub(crate) fn active() -> bool {
    MEMO.with(|memo| memo.borrow().is_some())
}

/// The top level of the repository `dir` is in (`read`), reused inside a snapshot.
pub(crate) fn top(
    dir: &Path,
    read: impl FnOnce() -> Result<Option<PathBuf>>,
) -> Result<Option<PathBuf>> {
    if let Some(top) = MEMO.with(|memo| {
        memo.borrow()
            .as_ref()
            .and_then(|memo| memo.tops.get(dir).cloned())
    }) {
        return Ok(top);
    }
    READS.with(|reads| reads.set(reads.get() + 1));
    let top = read()?;
    MEMO.with(|memo| {
        if let Some(memo) = memo.borrow_mut().as_mut() {
            memo.tops.insert(dir.to_path_buf(), top.clone());
        }
    });
    Ok(top)
}

/// The repository at `top`'s listing for `crate::tree` (`read`), reused inside a snapshot.
pub(crate) fn listing(
    top: &Path,
    read: impl FnOnce() -> Result<crate::tree::Listing>,
) -> Result<Arc<crate::tree::Listing>> {
    if let Some(listing) = MEMO.with(|memo| {
        memo.borrow()
            .as_ref()
            .and_then(|memo| memo.listings.get(top).cloned())
    }) {
        return Ok(listing);
    }
    READS.with(|reads| reads.set(reads.get() + 1));
    let listing = Arc::new(read()?);
    MEMO.with(|memo| {
        if let Some(memo) = memo.borrow_mut().as_mut() {
            memo.listings.insert(top.to_path_buf(), listing.clone());
        }
    });
    Ok(listing)
}

#[cfg(test)]
mod tests;

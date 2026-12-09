//! Which blobs of a failed fetch can't be had. One blob the remote won't serve fails the whole
//! `git fetch`, so a failed batch is split in halves until each failure is down to its blob, and
//! the rest of the batch is fetched after all. A fetch that fails for every blob (no
//! credentials, the remote down) is told apart first, by fetching the batch's first and last
//! blob alone and, when both fail, the blobs between them at once: three more fetches rather
//! than one per blob.

/// How many fetches splitting one batch may make, so a batch with many unservable blobs stays a
/// few fetches more, never one per blob: what's left when they run out counts as failed.
const MOST_SPLITS: usize = 32;

/// Fetches `oids` with `attempt`, and returns each blob that couldn't be fetched, with why.
pub(super) fn fetch<'a>(
    oids: &[&'a str],
    attempt: &mut dyn FnMut(&[&str]) -> Result<(), String>,
) -> Vec<(&'a str, String)> {
    let Err(why) = attempt(oids) else {
        return Vec::new();
    };
    let all = |why: &str| oids.iter().map(|oid| (*oid, why.to_string())).collect();
    let [first, .., last] = oids else {
        return all(&why);
    };
    let (first_alone, last_alone) = (attempt(&[first]), attempt(&[last]));
    let middle = &oids[1..oids.len() - 1];
    if let (Err(first_why), Err(last_why)) = (&first_alone, &last_alone) {
        // Both ends bad: every blob failing, or two bad blobs that sort first and last. The
        // ones between tell them apart, in one more fetch.
        if middle.is_empty() || attempt(middle).is_ok() {
            return vec![(*first, first_why.clone()), (*last, last_why.clone())];
        }
        return all(first_why);
    }
    let mut failed = Vec::new();
    let mut budget = MOST_SPLITS;
    for (oid, alone) in [(*first, first_alone), (*last, last_alone)] {
        if let Err(why) = alone {
            failed.push((oid, why));
        }
    }
    split(
        &oids[1..oids.len() - 1],
        &why,
        attempt,
        &mut budget,
        &mut failed,
    );
    failed
}

/// Fetches `oids`, known to hold a blob that fails with `why`, half by half.
fn split<'a>(
    oids: &[&'a str],
    why: &str,
    attempt: &mut dyn FnMut(&[&str]) -> Result<(), String>,
    budget: &mut usize,
    failed: &mut Vec<(&'a str, String)>,
) {
    if oids.is_empty() {
        return;
    }
    if oids.len() == 1 || *budget < 2 {
        let why = match *budget {
            0 => why.to_string(),
            _ => {
                *budget -= 1;
                match attempt(oids) {
                    Ok(()) => return,
                    Err(why) => why,
                }
            }
        };
        failed.extend(oids.iter().map(|oid| (*oid, why.clone())));
        return;
    }
    let (left, right) = oids.split_at(oids.len() / 2);
    for half in [left, right] {
        // Out of fetches: what's left counts as failed, never as fetched.
        if *budget == 0 {
            failed.extend(half.iter().map(|oid| (*oid, why.to_string())));
            continue;
        }
        *budget -= 1;
        if let Err(why) = attempt(half) {
            split_known(half, &why, attempt, budget, failed);
        }
    }
}

/// [`split`] for a part already fetched and failed: halves it without fetching it again.
fn split_known<'a>(
    oids: &[&'a str],
    why: &str,
    attempt: &mut dyn FnMut(&[&str]) -> Result<(), String>,
    budget: &mut usize,
    failed: &mut Vec<(&'a str, String)>,
) {
    match oids {
        [oid] => failed.push((*oid, why.to_string())),
        _ => split(oids, why, attempt, budget, failed),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A remote that won't serve the blobs in `bad`, counting fetches.
    fn remote<'a>(
        bad: &'a [&'a str],
        fetches: &'a mut usize,
    ) -> impl FnMut(&[&str]) -> Result<(), String> + 'a {
        move |oids| {
            *fetches += 1;
            match oids.iter().find(|oid| bad.contains(oid)) {
                Some(oid) => Err(format!("{oid} is not servable")),
                None => Ok(()),
            }
        }
    }

    fn oids(n: usize) -> Vec<String> {
        (0..n).map(|i| format!("{i:040x}")).collect()
    }

    #[test]
    fn one_bad_blob_fails_alone_and_names_itself() {
        let all = oids(1000);
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let bad = [refs[3]];
        let mut fetches = 0;
        let failed = fetch(&refs, &mut remote(&bad, &mut fetches));
        assert_eq!(failed, [(refs[3], format!("{} is not servable", refs[3]))]);
        assert!(fetches <= 3 + 2 * 10, "{fetches} fetches");
    }

    #[test]
    fn a_fetch_that_fails_for_every_blob_costs_three_more_fetches() {
        let all = oids(1000);
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let mut fetches = 0;
        let failed = fetch(&refs, &mut |_: &[&str]| {
            fetches += 1;
            Err("no credentials".to_string())
        });
        assert_eq!(failed.len(), 1000);
        assert_eq!(fetches, 4);
    }

    #[test]
    fn many_bad_blobs_stay_within_the_budget_and_none_is_lost() {
        let all = oids(1000);
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let bad: Vec<&str> = refs.iter().copied().step_by(50).skip(1).collect();
        let mut fetches = 0;
        let failed = fetch(&refs, &mut remote(&bad, &mut fetches));
        assert!(fetches <= 3 + MOST_SPLITS, "{fetches} fetches");
        for oid in &bad {
            assert!(
                failed.iter().any(|(failed, _)| failed == oid),
                "{oid} was lost"
            );
        }
    }

    #[test]
    fn the_first_blob_bad_still_fetches_the_rest() {
        let all = oids(10);
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let bad = [refs[0]];
        let mut fetches = 0;
        let failed = fetch(&refs, &mut remote(&bad, &mut fetches));
        assert_eq!(failed.len(), 1);
        assert_eq!(failed[0].0, refs[0]);
    }

    /// Round 3 of #484: two bad blobs that sort first and last never make the good ones between
    /// them count as failed.
    #[test]
    fn bad_blobs_first_and_last_still_fetch_the_rest() {
        let all = oids(10);
        let refs: Vec<&str> = all.iter().map(String::as_str).collect();
        let bad = [refs[0], refs[9]];
        let mut fetches = 0;
        let failed = fetch(&refs, &mut remote(&bad, &mut fetches));
        let failed: Vec<&str> = failed.iter().map(|(oid, _)| *oid).collect();
        assert_eq!(failed, bad);
        assert_eq!(fetches, 4);
    }
}

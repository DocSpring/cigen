//! The shape of a pass's key, and of a `changed_from_main:` baseline's (#837).

/// `cigen/<scheme>/<generation>/<job id>/<hash>`, as DIRECTION.md specifies it and cigen's
/// client checks it: scheme and generation are numbers that fit in 32 bits with no leading
/// zero, the job id is letters, digits, `-` and `_`, and the hash is 64 lowercase hex characters.
pub fn valid_key(key: &str) -> bool {
    let number = |part: &str| {
        part.parse::<u32>().is_ok()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'))
    };
    let job_id = |part: &str| {
        !part.is_empty()
            && part
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    let hash = |part: &str| {
        part.len() == 64
            && part
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    matches!(
        key.split('/').collect::<Vec<_>>().as_slice(),
        ["cigen", scheme, generation, job, digest]
            if number(scheme) && number(generation) && job_id(job) && hash(digest)
    )
}

/// `cigen-baseline/<scheme>/<generation>/<job id>/<commit>/<hash>`: a `changed_from_main:`
/// baseline, which says the job's hash at a commit of the default branch. Scheme, generation, job
/// id and hash are as in [`valid_key`]; the commit is a 40- or 64-character lowercase hex object
/// id. No key is both a pass's and a baseline's, so a pass lookup never reads a baseline.
pub fn valid_baseline_key(key: &str) -> bool {
    let Some(rest) = key.strip_prefix("cigen-baseline/") else {
        return false;
    };
    let parts: Vec<&str> = rest.split('/').collect();
    let [scheme, generation, job, commit, hash] = parts.as_slice() else {
        return false;
    };
    let hex = |part: &str| {
        part.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    };
    matches!(commit.len(), 40 | 64)
        && hex(commit)
        && valid_key(&format!("cigen/{scheme}/{generation}/{job}/{hash}"))
}

#[cfg(test)]
mod tests {
    use super::{valid_baseline_key, valid_key};

    #[test]
    fn baseline_keys_are_never_pass_keys() {
        let hash = "9f2c".repeat(16);
        let commit = "ab12".repeat(10);
        let baseline = format!("cigen-baseline/1/0/build/{commit}/{hash}");
        assert!(valid_baseline_key(&baseline));
        assert!(!valid_key(&baseline));
        assert!(valid_baseline_key(&format!(
            "cigen-baseline/1/0/build/{hash}/{hash}"
        )));
        assert!(!valid_baseline_key(&format!("cigen/1/0/build/{hash}")));
        for bad in [
            format!("cigen-baseline/1/0/build/{hash}"),
            format!("cigen-baseline/1/0/build/{}/{hash}", &commit[1..]),
            format!("cigen-baseline/1/0/build/{}/{hash}", commit.to_uppercase()),
            format!("cigen-baseline/01/0/build/{commit}/{hash}"),
            format!("cigen-baseline/1/0/bu ild/{commit}/{hash}"),
            format!("cigen-baseline/1/0/build/{commit}/{hash}/x"),
        ] {
            assert!(!valid_baseline_key(&bad), "{bad}");
        }
    }

    #[test]
    fn keys_must_have_cigens_shape() {
        let hash = "9f2c".repeat(16);
        assert!(valid_key(&format!("cigen/1/0/test/{hash}")));
        assert!(valid_key(&format!(
            "cigen/12/3/build_linux-arm/{}",
            "00ff".repeat(16)
        )));
        assert!(valid_key(&format!("cigen/4294967295/0/test/{hash}")));
        for bad in [
            format!("cigen/1/0/test/{}", &hash[1..]),
            format!("cigen/1/0/test/{hash}0"),
            format!("cigen/01/0/test/{hash}"),
            format!("cigen/1/00/test/{hash}"),
            format!("cigen/4294967296/0/test/{hash}"),
            format!("cigen/1/0/test/{}", hash.to_uppercase()),
        ] {
            assert!(!valid_key(&bad), "{bad}");
        }
        for bad in [
            "cigen/1/0/test",
            "cigen/1/0/test/9f2c/extra",
            "cigen/x/0/test/9f2c",
            "cigen/1/0//9f2c",
            "cigen/1/0/te st/9f2c",
            "cigen/1/0/test/9F2C",
            "other/1/0/test/9f2c",
        ] {
            assert!(!valid_key(bad), "{bad}");
        }
    }
}

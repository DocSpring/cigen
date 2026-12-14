//! The shape of a pass's key.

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

#[cfg(test)]
mod tests {
    use super::valid_key;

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

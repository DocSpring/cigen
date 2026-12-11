//! Copies from cloud storage (#634): `aws s3 cp`/`sync`/`mv`, `gsutil` and `gcloud storage`
//! `cp`/`rsync`/`mv`, `rclone copy`/`copyto`/`sync`/`move`/`moveto`/`copyurl`, `azcopy
//! copy`/`sync` and `az storage blob`/`file` `download`/`download-batch`. Each writes the local
//! files or folders it copies into, with what the bucket held on that run.

use super::super::lex::Word;

/// `aws s3`'s options that take a value as the next word.
const AWS_VALUES: &[&str] = &[
    "--region",
    "--profile",
    "--endpoint-url",
    "--exclude",
    "--include",
    "--acl",
    "--storage-class",
    "--sse",
    "--sse-kms-key-id",
    "--sse-c",
    "--sse-c-key",
    "--content-type",
    "--content-encoding",
    "--content-disposition",
    "--content-language",
    "--cache-control",
    "--expires",
    "--grants",
    "--metadata",
    "--metadata-directive",
    "--page-size",
    "--output",
    "--query",
    "--source-region",
    "--request-payer",
    "--expected-size",
    "--website-redirect",
    "--ca-bundle",
    "--color",
    "--cli-read-timeout",
    "--cli-connect-timeout",
];

/// `gsutil`'s and `gcloud storage`'s options that take a value as the next word.
const GS_VALUES: &[&str] = &[
    "-h",
    "-o",
    "-x",
    "-z",
    "-j",
    "-a",
    "-s",
    "--project",
    "--billing-project",
    "--content-type",
    "--cache-control",
    "--exclude",
    "--include",
    "--storage-class",
    "--predefined-acl",
    "--configuration",
    "--account",
    "--impersonate-service-account",
    "--verbosity",
];

/// `rclone`'s options that take a value as the next word.
const RCLONE_VALUES: &[&str] = &[
    "--config",
    "--transfers",
    "--checkers",
    "--include",
    "--exclude",
    "--filter",
    "--include-from",
    "--exclude-from",
    "--filter-from",
    "--files-from",
    "--log-file",
    "--log-level",
    "--max-age",
    "--min-age",
    "--max-size",
    "--min-size",
    "--bwlimit",
    "--retries",
    "--low-level-retries",
    "--stats",
    "--timeout",
    "--contimeout",
    "--backup-dir",
    "--suffix",
];

/// `az storage`'s options whose value is the local file or folder a download writes.
const AZ_TARGETS: &[&str] = &["-f", "--file", "-d", "--destination", "--dest", "--path"];

/// The local files and folders the cloud copy `name` with `args` writes into: `None` when it isn't
/// one, empty when it only uploads or copies between buckets.
pub(in crate::inputs::paths::strict) fn destinations<'a>(
    name: &str,
    args: &'a [Word],
) -> Option<Vec<&'a str>> {
    let texts: Vec<&str> = args.iter().map(|word| word.text.as_str()).collect();
    let after = |words: &[&str]| {
        (texts.iter())
            .position(|text| words.contains(text))
            .map(|at| &args[at + 1..])
    };
    match name {
        "aws" if texts.contains(&"s3") => {
            let rest = after(&["cp", "sync", "mv"])?;
            Some(local_after_remote(rest, AWS_VALUES, any_url))
        }
        // Either reads `s3://` too, and any scheme it may learn.
        "gsutil" => {
            let rest = after(&["cp", "rsync", "mv"])?;
            Some(local_after_remote(rest, GS_VALUES, any_url))
        }
        "gcloud" if texts.contains(&"storage") => {
            let rest = after(&["cp", "rsync", "mv"])?;
            Some(local_after_remote(rest, GS_VALUES, any_url))
        }
        "rclone" => {
            let rest = after(&["copy", "copyto", "sync", "move", "moveto", "copyurl"])?;
            Some(local_after_remote(rest, RCLONE_VALUES, rclone_remote))
        }
        "azcopy" => {
            let rest = after(&["copy", "cp", "sync"])?;
            Some(local_after_remote(rest, &[], any_url))
        }
        "az" if texts.contains(&"storage") => {
            after(&["download", "download-batch"])?;
            Some(values(args, AZ_TARGETS))
        }
        _ => None,
    }
}

/// Whether `text` is a URL (`gs://b`, `s3://b`, `https://…`). A `file://` URL is a local path.
fn any_url(text: &str) -> bool {
    text.contains("://") && !text.trim_matches(['"', '\'']).starts_with("file://")
}

/// Whether `text` names an rclone remote (`remote:path`, `:s3:bucket`) or a URL, not a local
/// path (`ci`, `./a:b`, `/tmp/x`).
fn rclone_remote(text: &str) -> bool {
    let text = text.trim_matches(['"', '\'']);
    match text.find(':') {
        Some(at) => !text[..at].contains('/'),
        None => false,
    }
}

/// The operands of `args` after the first remote one that aren't remote: where a copy from a
/// bucket writes. An option in `values` takes the next word; any other option takes none, so an
/// option value cigen doesn't know counts as a destination, never the reverse. With no operand
/// cigen reads as remote, every operand may be where it writes.
fn local_after_remote<'a>(
    args: &'a [Word],
    values: &[&str],
    remote: impl Fn(&str) -> bool,
) -> Vec<&'a str> {
    let mut found = Vec::new();
    let mut operands = Vec::new();
    let mut seen_remote = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let text = word.text.as_str();
        let option = text.starts_with('-') && text != "-";
        if values.contains(&text) {
            words.next();
        } else if !option && remote(text) {
            seen_remote = true;
        } else if !option {
            // `file://ci/gen.sh` writes `ci/gen.sh`.
            let text = text.strip_prefix("file://").unwrap_or(text);
            operands.push(text);
            if seen_remote {
                found.push(text);
            }
        }
    }
    if seen_remote { found } else { operands }
}

/// The values of the options `names` in `args`: `--name VALUE`, `--name=VALUE` and a short
/// option's attached value (`-f/opt/t`).
fn values<'a>(args: &'a [Word], names: &[&str]) -> Vec<&'a str> {
    let mut found = Vec::new();
    for (index, word) in args.iter().enumerate() {
        let text = word.text.as_str();
        if names.contains(&text) {
            found.extend(args.get(index + 1).map(|next| next.text.as_str()));
        } else if let Some((name, value)) = text.split_once('=')
            && names.contains(&name)
        {
            found.push(value);
        } else if let Some(name) = (names.iter()).find(|name| {
            !name.starts_with("--") && text.starts_with(**name) && text.len() > name.len()
        }) {
            found.push(&text[name.len()..]);
        }
    }
    found
}

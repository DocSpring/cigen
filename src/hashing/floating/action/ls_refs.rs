//! Git's smart-HTTP protocol, version 2, `ls-refs`: the commit a tag or branch of a repository
//! points to, in one request, with no git binary (a container job may have none) and no REST
//! call (60 an hour per address without a token). One `POST <repo>.git/git-upload-pack` asks
//! for the refs under `refs/tags/<name>` and `refs/heads/<name>`, peeled.

use anyhow::{Context, Result, bail};
use std::time::Duration;

/// A ref a name stands for in one repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Found {
    /// The commit the name points to: a tag's (peeled, for an annotated tag) or a branch's.
    Commit(String),
    /// No tag or branch has the name.
    Missing,
    /// Both a tag and a branch have the name, at these commits.
    Both { tag: String, branch: String },
    /// The server has no such repository (it answered 404).
    NoRepository,
}

/// The most an answer may hold: a few refs take a few hundred bytes, and a hostile server
/// mustn't fill the memory.
const MOST: u64 = 1 << 20;

/// One pkt-line: four hex digits of length (its own four included), then the payload.
fn pkt(text: &str) -> Vec<u8> {
    let mut line = format!("{:04x}", text.len() + 4).into_bytes();
    line.extend_from_slice(text.as_bytes());
    line
}

/// The request body asking for `name`'s tag and branch.
pub(super) fn request(name: &str) -> Vec<u8> {
    let mut body = pkt("command=ls-refs\n");
    body.extend_from_slice(b"0001");
    body.extend(pkt("peel\n"));
    body.extend(pkt(&format!("ref-prefix refs/tags/{name}\n")));
    body.extend(pkt(&format!("ref-prefix refs/heads/{name}\n")));
    body.extend_from_slice(b"0000");
    body
}

/// What the answer to [`request`] says `name` points to. A prefix also brings longer names
/// (`refs/tags/v4` brings `refs/tags/v4.1.0`), which are left out.
pub(super) fn parse(answer: &[u8], name: &str) -> Result<Found> {
    let (mut tag, mut branch) = (None, None);
    let mut rest = answer;
    loop {
        let length = rest
            .get(..4)
            .context("the answer ends without a flush packet")?;
        let length = usize::from_str_radix(std::str::from_utf8(length)?, 16)
            .context("the answer isn't git's pkt-line format")?;
        if length == 0 {
            break;
        }
        if length < 4 || rest.len() < length {
            bail!("the answer has a broken pkt-line");
        }
        let line = std::str::from_utf8(&rest[4..length])
            .context("a ref line isn't text")?
            .trim_end_matches('\n');
        rest = &rest[length..];
        if let Some(error) = line.strip_prefix("ERR ") {
            bail!("the server says: {error}");
        }
        let mut fields = line.split(' ');
        let (Some(oid), Some(refname)) = (fields.next(), fields.next()) else {
            bail!("a ref line cigen can't read: {line}");
        };
        let peeled = fields.find_map(|field| field.strip_prefix("peeled:"));
        let commit = peeled.unwrap_or(oid).to_ascii_lowercase();
        if !super::is_commit(&commit) {
            bail!("a ref line names `{commit}`, which isn't a full commit SHA: {line}");
        }
        if refname == format!("refs/tags/{name}") {
            tag = Some(commit);
        } else if refname == format!("refs/heads/{name}") {
            branch = Some(commit);
        }
    }
    Ok(match (tag, branch) {
        (Some(tag), Some(branch)) => Found::Both { tag, branch },
        (Some(commit), None) | (None, Some(commit)) => Found::Commit(commit),
        (None, None) => Found::Missing,
    })
}

/// Asks `server` (`https://github.com`) what `name` points to in `repository` (`owner/repo`),
/// with `token` as basic auth when there is one.
pub(super) fn ask(
    server: &str,
    repository: &str,
    name: &str,
    token: Option<&str>,
    timeout: Duration,
) -> Result<Found> {
    use base64::Engine;
    let url = format!(
        "{}/{repository}.git/git-upload-pack",
        server.trim_end_matches('/')
    );
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .http_status_as_error(false)
        .build()
        .into();
    let mut builder = agent
        .post(&url)
        .header("Content-Type", "application/x-git-upload-pack-request")
        .header("Accept", "application/x-git-upload-pack-result")
        .header("Git-Protocol", "version=2");
    if let Some(token) = token {
        let credentials =
            base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}"));
        builder = builder.header("Authorization", format!("Basic {credentials}"));
    }
    let mut response = builder
        .send(&request(name)[..])
        .with_context(|| format!("asking {url}"))?;
    match response.status().as_u16() {
        200 => {}
        404 => return Ok(Found::NoRepository),
        401 | 403 => bail!(
            "{server} won't show `{repository}` without credentials (it may be private: set `CIGEN_ACTIONS_TOKEN`)"
        ),
        status => bail!("{url} answered {status}"),
    }
    let answer = response
        .body_mut()
        .with_config()
        .limit(MOST)
        .read_to_vec()
        .with_context(|| format!("reading {url} (at most {MOST} bytes)"))?;
    parse(&answer, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(lines: &[&str]) -> Vec<u8> {
        let mut body: Vec<u8> = lines
            .iter()
            .flat_map(|line| pkt(&format!("{line}\n")))
            .collect();
        body.extend_from_slice(b"0000");
        body
    }

    const A: &str = "1111111111111111111111111111111111111111";
    const B: &str = "2222222222222222222222222222222222222222";
    const T: &str = "3333333333333333333333333333333333333333";

    #[test]
    fn the_request_asks_for_the_tag_and_the_branch_peeled() {
        let body = String::from_utf8(request("v4")).unwrap();
        assert_eq!(
            body,
            "0014command=ls-refs\n00010009peel\n001cref-prefix refs/tags/v4\n\
             001dref-prefix refs/heads/v4\n0000"
        );
    }

    #[test]
    fn a_tag_resolves_to_its_commit_and_longer_names_are_left_out() {
        let lines = [
            format!("{A} refs/tags/v4"),
            format!("{B} refs/tags/v4.1.0"),
            format!("{B} refs/heads/v4-dev"),
        ];
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        assert_eq!(
            parse(&answer(&lines), "v4").unwrap(),
            Found::Commit(A.into())
        );
    }

    #[test]
    fn an_annotated_tag_resolves_to_the_commit_it_peels_to() {
        let line = format!("{T} refs/tags/v1 peeled:{A}");
        assert_eq!(
            parse(&answer(&[&line]), "v1").unwrap(),
            Found::Commit(A.into())
        );
    }

    #[test]
    fn a_branch_resolves_and_a_missing_name_is_missing() {
        let line = format!("{B} refs/heads/main");
        assert_eq!(
            parse(&answer(&[&line]), "main").unwrap(),
            Found::Commit(B.into())
        );
        assert_eq!(parse(&answer(&[]), "main").unwrap(), Found::Missing);
    }

    #[test]
    fn a_name_that_is_a_tag_and_a_branch_is_both() {
        let lines = [format!("{A} refs/tags/v1"), format!("{B} refs/heads/v1")];
        let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
        assert_eq!(
            parse(&answer(&lines), "v1").unwrap(),
            Found::Both {
                tag: A.into(),
                branch: B.into()
            }
        );
    }

    #[test]
    fn an_error_or_a_broken_answer_is_an_error() {
        assert!(parse(&answer(&["ERR no such repository"]), "v1").is_err());
        assert!(parse(b"00", "v1").is_err());
        assert!(parse(b"0005", "v1").is_err());
        assert!(parse(b"zzzz", "v1").is_err());
        // An object id must be a full commit SHA.
        assert!(parse(&answer(&["abc refs/tags/v1"]), "v1").is_err());
        assert!(parse(&answer(&[&format!("{A} refs/tags/v1 peeled:xyz")]), "v1").is_err());
    }
}

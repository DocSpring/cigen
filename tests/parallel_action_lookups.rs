//! Many actions from other repositories fit the time cigen gives its requests (#853): their
//! refs, then their files at each commit, are looked up in parallel, and the job's hash doesn't
//! depend on the order the answers arrive in. A server on 127.0.0.1 stands in for GitHub,
//! answering each action after a delay of its own.

mod support;

use std::io::{BufRead, BufReader, Read, Write};
use std::time::{Duration, Instant};
use support::fixture_repo::FixtureRepo;

const ACTIONS: usize = 30;

fn commit(index: usize) -> String {
    format!("{index:040x}")
}

/// A server that answers `ls-refs` for `acme/a<i>`'s `v1` with [`commit`]`(i)`, and the
/// action's `action.yml` (a Docker action running `example/a<i>:1`), each after `delay(i)`.
fn server(delay: impl Fn(usize) -> Duration + Send + Sync + 'static) -> String {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let delay = std::sync::Arc::new(delay);
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { return };
            let delay = delay.clone();
            std::thread::spawn(move || answer(stream, &*delay));
        }
    });
    url
}

fn answer(mut stream: std::net::TcpStream, delay: &dyn Fn(usize) -> Duration) {
    let mut reader = BufReader::new(stream.try_clone().unwrap());
    let mut request = String::new();
    let _ = reader.read_line(&mut request);
    let mut length = 0;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        if let Some(value) = line.to_ascii_lowercase().strip_prefix("content-length:") {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let _ = reader.read_exact(&mut vec![0; length]);
    let path = request.split(' ').nth(1).unwrap_or("");
    let index = (path.strip_prefix("/acme/a"))
        .and_then(|rest| rest.split(['/', '.']).next())
        .and_then(|number| number.parse::<usize>().ok());
    let body = match index {
        Some(index) if path.ends_with("/git-upload-pack") => {
            let line = format!("{} refs/tags/v1\n", commit(index));
            format!("{:04x}{line}0000", line.len() + 4).into_bytes()
        }
        Some(index) if path.ends_with(&format!("/raw/{}/action.yml", commit(index))) => {
            format!("runs:\n  using: docker\n  image: docker://example/a{index}:1\n").into_bytes()
        }
        _ => {
            let _ = stream
                .write_all(b"HTTP/1.1 404 X\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            return;
        }
    };
    std::thread::sleep(delay(index.unwrap()));
    let head = format!(
        "HTTP/1.1 200 X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&body);
}

/// A job using every action, and the workflow's plan.
fn project() -> FixtureRepo {
    let repo = FixtureRepo::new();
    let steps: String = (0..ACTIONS)
        .map(|index| format!("          - uses: acme/a{index}@v1\n"))
        .collect();
    repo.write(
        "cigen.yml",
        &format!(
            "provider: github\nworkflows:\n  ci:\n    jobs:\n      test:\n        image: ubuntu-latest\n        inputs: [\"src/**\"]\n        steps:\n{steps}"
        ),
    )
    .write("src/lib.rs", "pub fn one() {}\n");
    repo.commit("initial");
    repo
}

/// `cigen <args>` against `server`, with how long it took and what it printed.
fn run(repo: &FixtureRepo, server: &str, args: &[&str]) -> (String, String, Duration) {
    let started = Instant::now();
    let output = support::cigen()
        .current_dir(repo.path())
        .env_remove("CIGEN_ACTION_REFS_FILE")
        .env_remove("CIGEN_ACTION_FILES")
        .env("GITHUB_SERVER_URL", server)
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    (
        String::from_utf8(output.stdout).unwrap(),
        String::from_utf8(output.stderr).unwrap(),
        started.elapsed(),
    )
}

/// Thirty actions at up to 0.5 s a request would take about 15 s one at a time, past the 10 s
/// all of them may take; in parallel they resolve, and two servers that answer in opposite
/// orders give byte-identical hashes and plans.
#[test]
fn many_actions_resolve_in_parallel_whatever_order_they_answer_in() {
    let repo = project();
    let rising = server(|index| Duration::from_millis(100 + (index as u64 * 137) % 400));
    let falling = server(|index| Duration::from_millis(500 - (index as u64 * 137) % 400));
    let (first, warnings, _) = run(&repo, &rising, &["hash", "--job", "test"]);
    assert!(!warnings.contains("couldn't be resolved"), "{warnings}");
    let (second, warnings, _) = run(&repo, &falling, &["hash", "--job", "test"]);
    assert!(!warnings.contains("couldn't be resolved"), "{warnings}");
    assert_eq!(first, second);
    let (plan_one, warnings, _) = run(&repo, &rising, &["plan"]);
    assert!(!warnings.contains("couldn't be resolved"), "{warnings}");
    let (plan_two, _, _) = run(&repo, &falling, &["plan"]);
    assert_eq!(plan_one, plan_two);
}

/// A server that never answers in time still stops cigen at the deadline: the jobs run.
#[test]
fn a_hung_server_stops_at_the_deadline() {
    let repo = project();
    let hung = server(|_| Duration::from_secs(60));
    // The first run may build the provider plugins, so the second one is timed.
    let (first, warnings, _) = run(&repo, &hung, &["hash", "--job", "test"]);
    assert!(warnings.contains("couldn't be resolved"), "{warnings}");
    let (second, _, took) = run(&repo, &hung, &["hash", "--job", "test"]);
    assert!(took < Duration::from_secs(16), "{took:?}");
    assert_ne!(first, second);
}

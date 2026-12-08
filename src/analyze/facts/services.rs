//! The facts of a job's service containers: how often Docker runs each one's health check. A
//! check keeps running for the whole job, not only until the service is ready, so an interval of
//! milliseconds competes with the job's own work (#335).

use serde_yaml::Value;

/// The `--health-interval` of each of the job's services that sets one, in milliseconds, in
/// the order they're written. A value cigen can't read as a Go duration is left out.
pub(super) fn health_intervals_ms(job: &Value) -> Vec<u64> {
    let Some(Value::Mapping(services)) = job.get("services") else {
        return Vec::new();
    };
    services
        .values()
        .filter_map(|service| service.get("options")?.as_str())
        .filter_map(health_interval)
        .filter_map(duration_ms)
        .collect()
}

/// The value of `--health-interval` in a container's `options`, as `--health-interval 10ms` or
/// `--health-interval=10ms`.
fn health_interval(options: &str) -> Option<&str> {
    let mut words = options.split_whitespace();
    while let Some(word) = words.next() {
        if word == "--health-interval" {
            return words.next();
        }
        if let Some(value) = word.strip_prefix("--health-interval=") {
            return Some(value);
        }
    }
    None
}

/// A Go duration (`10ms`, `1.5s`, `1m30s`, `500us`), as Docker reads it, in whole milliseconds
/// rounded down, but at least 1 for any duration above zero: Docker reads zero as unset, so a
/// sub-millisecond interval mustn't look like one. None for anything else.
fn duration_ms(text: &str) -> Option<u64> {
    let mut rest = text.trim_matches(|c| c == '"' || c == '\'');
    if rest.is_empty() {
        return None;
    }
    let mut total = 0.0_f64;
    while !rest.is_empty() {
        let number_end = rest
            .find(|c: char| !(c.is_ascii_digit() || c == '.'))
            .unwrap_or(rest.len());
        let number: f64 = rest[..number_end].parse().ok()?;
        rest = &rest[number_end..];
        let unit_end = rest
            .find(|c: char| c.is_ascii_digit() || c == '.')
            .unwrap_or(rest.len());
        let per_ms = match &rest[..unit_end] {
            "ns" => 1e-6,
            "us" | "µs" => 1e-3,
            "ms" => 1.0,
            "s" => 1e3,
            "m" => 60e3,
            "h" => 3600e3,
            _ => return None,
        };
        total += number * per_ms;
        rest = &rest[unit_end..];
    }
    Some(if total > 0.0 {
        (total as u64).max(1)
    } else {
        0
    })
}

#[cfg(test)]
mod tests {
    use super::{duration_ms, health_intervals_ms};

    #[test]
    fn go_durations_read_as_docker_reads_them() {
        assert_eq!(duration_ms("10ms"), Some(10));
        assert_eq!(duration_ms("2s"), Some(2000));
        assert_eq!(duration_ms("1.5s"), Some(1500));
        assert_eq!(duration_ms("1m30s"), Some(90_000));
        assert_eq!(duration_ms("500us"), Some(1));
        assert_eq!(duration_ms("0s"), Some(0));
        assert_eq!(duration_ms("0ms"), Some(0));
        assert_eq!(duration_ms("'5s'"), Some(5000));
        for bad in ["", "10", "fast", "10 ms", "s"] {
            assert_eq!(duration_ms(bad), None, "{bad}");
        }
    }

    #[test]
    fn each_service_with_an_interval_counts() {
        let job: serde_yaml::Value = serde_yaml::from_str(
            "services:\n  postgres:\n    image: postgres\n    options: >-\n      --health-cmd pg_isready\n      --health-interval 10ms\n  redis:\n    options: --health-interval=2s --health-retries 5\n  plain:\n    image: nginx\n",
        )
        .unwrap();
        assert_eq!(health_intervals_ms(&job), [10, 2000]);
    }
}

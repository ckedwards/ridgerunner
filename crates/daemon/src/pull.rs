//! What Fix CI and Address review comments need from GitHub, through `gh`
//! in the login shell, where its sign-in is: the failing checks with their
//! logs' last lines, and how many review threads aren't resolved.

use crate::commands::Plain;
use crate::in_login_shell;
use proto::{FailedCheck, LOG_LINES};

/// The failing checks of the pull request of the branch checked out at
/// `path`, each Actions job's with the last lines of its failed steps.
pub fn failed_checks(path: &str) -> Result<Vec<FailedCheck>, String> {
    let args = ["pr", "checks", "--json", "name,bucket,link,workflow"].map(String::from);
    // It exits 1 with checks failing and 8 with some pending, still
    // answering.
    let output = in_login_shell("gh", &args)
        .current_dir(path)
        .output()
        .map_err(|e| format!("gh: {e}"))?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let Ok(checks) = serde_json::from_str::<serde_json::Value>(&stdout) else {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    };
    let mut failed = parse_failed(&checks);
    for check in &mut failed {
        let Some(job) = job_id(&check.link) else {
            continue;
        };
        let args = ["run", "view", "--job", job, "--log-failed"].map(String::from);
        if let Ok(output) = in_login_shell("gh", &args).current_dir(path).output()
            && output.status.success()
        {
            check.log = cut_log(&output.stdout);
        }
    }
    Ok(failed)
}

/// `gh pr checks --json`'s failing checks, their logs not read yet.
fn parse_failed(checks: &serde_json::Value) -> Vec<FailedCheck> {
    let text =
        |check: &serde_json::Value, key: &str| check[key].as_str().unwrap_or_default().to_string();
    (checks.as_array().into_iter().flatten())
        .filter(|check| check["bucket"] == "fail")
        .map(|check| FailedCheck {
            name: text(check, "name"),
            workflow: text(check, "workflow"),
            link: text(check, "link"),
            log: String::new(),
        })
        .collect()
}

/// An Actions job's id, from its page: `…/actions/runs/1/job/2` is 2.
fn job_id(link: &str) -> Option<&str> {
    let (_, rest) = link.split_once("/actions/runs/")?;
    let (_, job) = rest.split_once("/job/")?;
    let job = job.split(['/', '?', '#']).next()?;
    (!job.is_empty() && job.bytes().all(|b| b.is_ascii_digit())).then_some(job)
}

/// `gh run view --log-failed`'s output as the agent reads it: each line
/// without the job, step and timestamp it starts with, nor its escapes, and
/// only the last [`LOG_LINES`].
fn cut_log(log: &[u8]) -> String {
    let mut plain = Plain::default();
    let mut text = plain.feed(log);
    text.push_str(&plain.finish());
    let lines: Vec<&str> = text
        .lines()
        .map(|line| {
            let message = line.splitn(3, '\t').nth(2).unwrap_or(line);
            match message.split_once(' ') {
                Some((stamp, rest)) if is_timestamp(stamp) => rest,
                _ if is_timestamp(message) => "",
                _ => message,
            }
        })
        .collect();
    lines[lines.len().saturating_sub(LOG_LINES)..].join("\n")
}

/// Whether `word` is a log line's timestamp: `2026-12-21T10:00:00.1234567Z`.
fn is_timestamp(word: &str) -> bool {
    let b = word.as_bytes();
    b.len() >= 20
        && b[..4].iter().all(u8::is_ascii_digit)
        && b[4] == b'-'
        && b[10] == b'T'
        && word.ends_with('Z')
}

/// How many review threads of the pull request at `url` aren't resolved.
pub fn review_threads(path: &str, url: &str) -> Result<u32, String> {
    let (owner, name, number) = pull_request_at(url).ok_or(format!("Not a pull request: {url}"))?;
    let query = "query($owner: String!, $name: String!, $number: Int!) { \
        repository(owner: $owner, name: $name) { pullRequest(number: $number) { \
        reviewThreads(first: 100) { nodes { isResolved } } } } }";
    let args = [
        "api".to_string(),
        "graphql".into(),
        "-f".into(),
        format!("query={query}"),
        // Strings as they are, as -F makes a number of one that looks like
        // it; the number as one.
        "-f".into(),
        format!("owner={owner}"),
        "-f".into(),
        format!("name={name}"),
        "-F".into(),
        format!("number={number}"),
    ];
    let output = in_login_shell("gh", &args)
        .current_dir(path)
        .output()
        .map_err(|e| format!("gh: {e}"))?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_string());
    }
    count_unresolved(&String::from_utf8_lossy(&output.stdout))
}

/// A pull request's repository and number, from its page:
/// `https://github.com/o/r/pull/7` is (o, r, 7).
fn pull_request_at(url: &str) -> Option<(&str, &str, u64)> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let mut parts = rest.split('/').skip(1);
    let (owner, name) = (parts.next()?, parts.next()?);
    (parts.next()? == "pull").then_some(())?;
    let number = parts.next()?.parse().ok()?;
    Some((owner, name, number))
}

fn count_unresolved(json: &str) -> Result<u32, String> {
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    let threads = &v["data"]["repository"]["pullRequest"]["reviewThreads"]["nodes"];
    let threads = threads
        .as_array()
        .ok_or("No review threads in gh's answer")?;
    Ok(threads.iter().filter(|t| t["isResolved"] == false).count() as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_failing_checks_are_kept() {
        let checks = serde_json::json!([
            {"name": "check", "bucket": "fail", "workflow": "CI",
             "link": "https://github.com/o/r/actions/runs/11/job/22"},
            {"name": "title", "bucket": "pass", "workflow": "Pull request", "link": ""},
            {"name": "deploy", "bucket": "pending", "workflow": "", "link": ""},
            {"name": "ext", "bucket": "fail", "workflow": "", "link": "https://ci.example/1"},
        ]);
        let failed = parse_failed(&checks);
        let names: Vec<&str> = failed.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["check", "ext"]);
        assert_eq!(failed[0].workflow, "CI");
        assert_eq!(job_id(&failed[0].link), Some("22"));
        assert_eq!(job_id(&failed[1].link), None, "not an Actions job");
        assert_eq!(
            job_id("https://github.com/o/r/actions/runs/1/job/2?pr=3"),
            Some("2")
        );
    }

    #[test]
    fn a_log_is_cut_to_its_messages_and_last_lines() {
        let log = "check\tRun tests\t2026-12-21T10:00:00.1234567Z \x1b[31merror\x1b[0m: it broke\n\
                   check\tRun tests\t2026-12-21T10:00:01.0000000Z\n\
                   check\tRun tests\t2026-12-21T10:00:02.0000000Z done\n";
        assert_eq!(cut_log(log.as_bytes()), "error: it broke\n\ndone");
        let long: String = (0..LOG_LINES + 5)
            .map(|i| format!("j\ts\t2026-12-21T10:00:00.0Z line {i}\n"))
            .collect();
        let cut = cut_log(long.as_bytes());
        assert_eq!(cut.lines().count(), LOG_LINES);
        assert!(cut.starts_with("line 5\n"), "{cut}");
        assert!(cut.ends_with(&format!("line {}", LOG_LINES + 4)));
    }

    #[test]
    fn unresolved_threads_are_counted() {
        assert_eq!(
            pull_request_at("https://github.com/o/r/pull/45"),
            Some(("o", "r", 45))
        );
        assert_eq!(pull_request_at("https://github.com/o/r/issues/45"), None);
        let answer = r#"{"data":{"repository":{"pullRequest":{"reviewThreads":{"nodes":[
            {"isResolved":false},{"isResolved":true},{"isResolved":false}]}}}}}"#;
        assert_eq!(count_unresolved(answer), Ok(2));
        assert!(count_unresolved(r#"{"data":{"repository":null}}"#).is_err());
    }
}

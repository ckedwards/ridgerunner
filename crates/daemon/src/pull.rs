//! What Fix CI and Address review comments need from GitHub, through `gh`
//! in the login shell, where its sign-in is: the failing checks with their
//! logs' last lines, and how many review threads aren't resolved.

use crate::commands::Plain;
use crate::{gh_output, in_login_shell};
use proto::{FailedCheck, LOG_LINES};
use serde_json::Value;
use std::collections::HashMap;

/// A pull request's checks, each counted once, by what came of it.
#[derive(Default)]
pub struct Checks {
    pub passed: u32,
    /// Running, or waiting to.
    pub running: u32,
    /// Cancelled, with no newer run of their workflow in their place. They
    /// didn't fail, so there's nothing in them to fix.
    pub cancelled: u32,
    /// By name, their logs not read yet.
    pub failed: Vec<FailedCheck>,
}

/// Counts `gh pr view --json statusCheckRollup`'s checks: a check run by its
/// conclusion, running until it has one; a commit status by its state.
/// What the app says of a pull request and what Fix CI is given both come
/// from here, so they agree on what fails.
///
/// A check that ran more than once, as when a re-run or an edit to the pull
/// request starts it again, counts once, by its latest run, as GitHub's own
/// page does. One cancelled for a newer run of its workflow doesn't count: its
/// name may match nothing in the newer run, as a matrix job cancelled before
/// it expanded is still named `Build (${{ matrix.platform }})`.
pub fn count_checks(rollup: &Value) -> Checks {
    let all = || rollup.as_array().into_iter().flatten();
    let mut newest: HashMap<&str, u64> = HashMap::new();
    for check in all() {
        if let Some(run) = run_id(word(check, "detailsUrl")) {
            let newest = newest.entry(word(check, "workflowName")).or_default();
            *newest = run.max(*newest);
        }
    }
    let superseded = |check: &Value| {
        outcome(check) == "CANCELLED"
            && run_id(word(check, "detailsUrl"))
                .is_some_and(|run| run < newest[word(check, "workflowName")])
    };
    let mut latest: HashMap<_, &Value> = HashMap::new();
    for check in all().filter(|check| !superseded(check)) {
        let name = ["__typename", "workflowName", "name", "context"].map(|key| word(check, key));
        latest
            .entry(name)
            .and_modify(|kept| {
                if word(check, "startedAt") > word(kept, "startedAt") {
                    *kept = check;
                }
            })
            .or_insert(check);
    }
    let mut checks = Checks::default();
    for check in latest.into_values() {
        match outcome(check) {
            "SUCCESS" | "NEUTRAL" | "SKIPPED" => checks.passed += 1,
            "PENDING" | "EXPECTED" | "" => checks.running += 1,
            "CANCELLED" => checks.cancelled += 1,
            _ => {
                let (name, link) = match word(check, "__typename") {
                    "StatusContext" => ("context", "targetUrl"),
                    _ => ("name", "detailsUrl"),
                };
                checks.failed.push(FailedCheck {
                    name: word(check, name).into(),
                    workflow: word(check, "workflowName").into(),
                    link: word(check, link).into(),
                    log: String::new(),
                });
            }
        }
    }
    (checks.failed).sort_by(|a, b| (&a.name, &a.workflow).cmp(&(&b.name, &b.workflow)));
    checks
}

/// What came of a check: its conclusion, empty while it runs or waits to, or a
/// commit status' state. A check run's `status` isn't read, as GitHub can leave
/// it at `IN_PROGRESS` for good on one that has finished.
fn outcome(check: &Value) -> &str {
    match word(check, "__typename") {
        "StatusContext" => word(check, "state"),
        _ => word(check, "conclusion"),
    }
}

/// The text at `key`, empty when there's none.
fn word<'a>(check: &'a Value, key: &str) -> &'a str {
    check[key].as_str().unwrap_or_default()
}

/// The failing checks of the pull request of the branch checked out at
/// `path`, each Actions job's with the last lines of its failed steps.
pub fn failed_checks(path: &str) -> Result<Vec<FailedCheck>, String> {
    let answer = gh_output(path, &["pr", "view", "--json", "statusCheckRollup"])?;
    let answer: Value = serde_json::from_str(&answer).map_err(|e| e.to_string())?;
    let mut failed = count_checks(&answer["statusCheckRollup"]).failed;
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

/// The id of the Actions run a job's page is in: `…/actions/runs/1/job/2` is
/// 1. A newer run's is higher.
fn run_id(link: &str) -> Option<u64> {
    let (_, rest) = link.split_once("/actions/runs/")?;
    rest.split(['/', '?', '#']).next()?.parse().ok()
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

    fn job(workflow: &str, name: &str, run: u64, started: &str, conclusion: &str) -> Value {
        serde_json::json!({
            "__typename": "CheckRun", "workflowName": workflow, "name": name,
            "status": "COMPLETED", "conclusion": conclusion,
            "startedAt": format!("2026-12-29T22:18:{started}Z"),
            "detailsUrl": format!("https://github.com/o/r/actions/runs/{run}/job/22"),
        })
    }

    /// Passed, failed, running and cancelled.
    fn counts(checks: &Checks) -> (u32, usize, u32, u32) {
        let failed = checks.failed.len();
        (checks.passed, failed, checks.running, checks.cancelled)
    }

    #[test]
    fn only_failing_checks_are_kept() {
        let checks = count_checks(&serde_json::json!([
            {"__typename": "StatusContext", "context": "ext", "state": "FAILURE",
             "targetUrl": "https://ci.example/1"},
            job("CI", "check", 11, "30", "FAILURE"),
            job("Pull request", "title", 12, "30", "SUCCESS"),
            {"__typename": "CheckRun", "name": "deploy", "status": "QUEUED"},
        ]));
        assert_eq!(counts(&checks), (1, 2, 1, 0));
        let failed = checks.failed;
        let names: Vec<&str> = failed.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["check", "ext"]);
        assert_eq!(failed[0].workflow, "CI");
        assert_eq!(job_id(&failed[0].link), Some("22"));
        assert_eq!(failed[1].link, "https://ci.example/1");
        assert_eq!(job_id(&failed[1].link), None, "not an Actions job");
        assert_eq!(
            job_id("https://github.com/o/r/actions/runs/1/job/2?pr=3"),
            Some("2")
        );
    }

    #[test]
    fn a_check_cancelled_for_a_newer_run_doesnt_count() {
        let unexpanded = "Ladybird (${{ matrix.platform }})";
        let checks = count_checks(&serde_json::json!([
            // Cancelled after the newer run's had started.
            job("Ladybird", "Engine changes", 77, "38", "CANCELLED"),
            job("Ladybird", unexpanded, 77, "35", "CANCELLED"),
            job("Ladybird", "Engine changes", 79, "37", "SUCCESS"),
            job("Ladybird", "Ladybird (linux-aarch64)", 79, "44", "SUCCESS"),
            job("Ladybird", "Ladybird (linux-x86_64)", 79, "45", "SUCCESS"),
        ]));
        assert_eq!(counts(&checks), (3, 0, 0, 0));
    }

    #[test]
    fn a_check_cancelled_with_no_newer_run_isnt_a_failure() {
        let checks = count_checks(&serde_json::json!([
            job("Ladybird", "Ladybird (linux-x86_64)", 77, "35", "CANCELLED"),
            // Newer, but another workflow's.
            job("CI", "check", 79, "36", "FAILURE"),
        ]));
        assert_eq!(counts(&checks), (0, 1, 0, 1));
        assert_eq!(checks.failed[0].name, "check");
    }

    #[test]
    fn a_check_with_a_conclusion_has_finished_whatever_its_status() {
        // As GitHub left a job of a run that had finished 13 hours before.
        let stuck = |name: &str, conclusion: &str| {
            let mut check = job("CI", name, 11, "30", conclusion);
            check["status"] = "IN_PROGRESS".into();
            check["completedAt"] = "2026-12-29T22:18:51Z".into();
            check
        };
        let checks = count_checks(&serde_json::json!([
            stuck("secrets", "SUCCESS"),
            stuck("check", "FAILURE"),
            {"__typename": "CheckRun", "name": "deploy", "status": "IN_PROGRESS",
             "conclusion": "", "completedAt": "0001-01-01T00:00:00Z"},
        ]));
        assert_eq!(counts(&checks), (1, 1, 1, 0));
        assert_eq!(checks.failed[0].name, "check");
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

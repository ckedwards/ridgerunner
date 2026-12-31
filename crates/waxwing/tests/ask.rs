//! `waxwing::ask::answer` against the fake model provider: the reply, an
//! error, and a late reply, with no key or prompt in any error.

use std::time::{Duration, Instant};

use waxwing::ask::answer;
use waxwing::testing::{FakeProvider, Reply};
use waxwing::wire::{Effort, Question, Secret};

const KEY: &str = "not-a-real-key-ask-lib";
const PROMPT: &str = "name a branch for the readme typo";

fn question(base: &str) -> Question {
    Question {
        system: "You name git branches.".into(),
        prompt: PROMPT.into(),
        model: "claude-haiku-5-5".into(),
        effort: Effort::Low,
        key: Secret::new(KEY.into()),
        base_url: Some(base.into()),
    }
}

#[tokio::test]
async fn the_reply_is_the_text_and_the_request_has_no_tools() {
    let fake = FakeProvider::start([Reply::text("fix/readme-typo")]).await;
    let text = answer(&question(fake.url()), Duration::from_secs(10))
        .await
        .unwrap();
    assert_eq!(text, "fix/readme-typo");

    let body = fake.requests().remove(0);
    assert_eq!(body["model"], "claude-haiku-5-5");
    assert_eq!(body["max_tokens"], 4096);
    assert_eq!(body["output_config"]["effort"], "low", "{body}");
    assert!(body.get("tools").is_none(), "{body}");
    assert!(
        body["system"]
            .to_string()
            .contains("You name git branches.")
    );
    assert_eq!(body["messages"].as_array().unwrap().len(), 1);
    assert!(body["messages"].to_string().contains(PROMPT), "{body}");
}

#[tokio::test]
async fn an_error_is_an_error_and_holds_no_key() {
    let body = format!("{{\"error\":{{\"message\":\"invalid x-api-key {KEY}\"}}}}");
    let fake = FakeProvider::start([Reply::failure(401, &body)]).await;
    let error = answer(&question(fake.url()), Duration::from_secs(10))
        .await
        .unwrap_err()
        .to_string();
    assert!(!error.is_empty());
    assert!(!error.contains(KEY), "{error}");
}

#[tokio::test]
async fn a_late_reply_ends_at_the_limit() {
    let fake = FakeProvider::start([Reply::text("late").after(Duration::from_secs(30))]).await;
    let started = Instant::now();
    let error = answer(&question(fake.url()), Duration::from_millis(300))
        .await
        .unwrap_err()
        .to_string();
    assert!(error.contains("didn't answer within"), "{error}");
    assert!(started.elapsed() < Duration::from_secs(5));
}

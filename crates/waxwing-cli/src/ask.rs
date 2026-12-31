//! `waxwing ask`: one question, with no session and no tools, and the reply's
//! text on stdout. Nothing is saved: no session, no log, and no file.
//!
//! With `--pipe` the question is one JSON line on stdin, its key in it, as
//! `ridged` sends it. Without, the question is the command line's, and its
//! key and address come from the config file, as for `run`.

use std::io::{Read, Write};
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use waxwing::ask;
use waxwing::wire::config::Config;
use waxwing::wire::{QUICK_EFFORT, QUICK_MODEL, Question, wipe};

use crate::Args;

/// How long a question may take, when the caller names no limit.
const LIMIT: u64 = 60;

pub async fn run(args: Args) -> Result<()> {
    let limit = Duration::from_secs(args.limit.unwrap_or(LIMIT));
    let question = if args.pipe {
        // The line holds the key: it's wiped once read, whether it parsed.
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .context("can't read the question from stdin")?;
        let parsed = serde_json::from_str::<Question>(text.trim())
            .map_err(|e| anyhow!("the question on stdin isn't one: {e}"));
        wipe(&mut text);
        parsed?
    } else {
        let prompt = prompt(args.positional)?;
        let config = Config::load().map_err(|e| anyhow!("the config file: {e}"))?;
        let key = config.key_source().resolve().map_err(|e| {
            anyhow!(
                "{e}\nSay where the key comes from in {}.",
                Config::path().map_or("the config file".into(), |p| p.display().to_string())
            )
        })?;
        Question {
            system: args.system.unwrap_or_default(),
            prompt,
            model: args.model.unwrap_or_else(|| QUICK_MODEL.into()),
            effort: args.effort.unwrap_or(QUICK_EFFORT),
            key,
            base_url: config.base_url,
        }
    };
    let reply = ask::answer(&question, limit).await?;
    let mut out = std::io::stdout();
    out.write_all(reply.as_bytes())?;
    out.flush()?;
    Ok(())
}

/// The prompt: the command line's words, or all of stdin for `-`.
fn prompt(positional: Vec<String>) -> Result<String> {
    match positional.into_iter().next() {
        Some(p) if p == "-" => {
            let mut text = String::new();
            std::io::stdin().read_to_string(&mut text)?;
            Ok(text)
        }
        Some(p) => Ok(p),
        None => bail!("ask takes a prompt, or --pipe to read the question from stdin"),
    }
}

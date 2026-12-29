//! The CLI's host: approves by a policy, runs commands itself, and runs a
//! checker after an edit if one is given.

use std::path::Path;
use std::process::Stdio;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use tokio::io::AsyncReadExt;
use waxwing::host::{Call, Command, Host, Ran, Review};

/// What waits for the user's yes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Ask {
    /// Nothing: every call runs.
    Never,
    /// Edits and commands.
    Changes,
}

pub struct LocalHost {
    pub ask: Ask,
    /// Run after each edit with `{file}` replaced by the file's path.
    pub problems: Option<String>,
    /// Environment variables kept out of commands: the key's, if it came
    /// from one.
    pub hidden_env: Vec<String>,
}

/// The most of a command's output kept; the shell tool sends the model less.
const KEEP: usize = 1 << 20;

#[async_trait]
impl Host for LocalHost {
    async fn review(&self, call: &Call) -> Review {
        match self.ask {
            Ask::Changes if call.changes => Review::Ask { prompt: None },
            _ => Review::Allow,
        }
    }

    async fn run(&self, command: Command) -> Result<Ran, String> {
        let mut c = tokio::process::Command::new("sh");
        c.arg("-c")
            .arg(&command.command)
            .current_dir(&command.dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        for var in &self.hidden_env {
            c.env_remove(var);
        }
        run(c).await
    }

    async fn problems(&self, path: &Path) -> Option<String> {
        let template = self.problems.as_ref()?;
        let quoted = format!("'{}'", path.display().to_string().replace('\'', r"'\''"));
        let mut c = tokio::process::Command::new("sh");
        c.arg("-c")
            .arg(template.replace("{file}", &quoted))
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .kill_on_drop(true);
        for var in &self.hidden_env {
            c.env_remove(var);
        }
        match run(c).await {
            Ok(ran) => Some(ran.output.trim().to_string()),
            Err(e) => Some(format!("the checker didn't run: {e}")),
        }
    }
}

/// Runs a command in a process group of its own, with its output and errors
/// in one text as they came. Dropping the future kills the whole group, so a
/// cancelled turn leaves nothing behind.
async fn run(mut c: tokio::process::Command) -> Result<Ran, String> {
    let mut child = c.spawn().map_err(|e| e.to_string())?;
    let group = child.id().map(|id| id as i32);
    struct Kill(Option<i32>);
    impl Drop for Kill {
        fn drop(&mut self) {
            if let Some(group) = self.0 {
                // SAFETY: kill(2) with a negative pid signals that group.
                unsafe { libc::kill(-group, libc::SIGKILL) };
            }
        }
    }
    let mut kill = Kill(group);
    let output = Arc::new(Mutex::new(Vec::new()));
    let pump = |mut r: Box<dyn tokio::io::AsyncRead + Unpin + Send>, out: Arc<Mutex<Vec<u8>>>| async move {
        let mut buf = [0u8; 8192];
        while let Ok(n) = r.read(&mut buf).await {
            if n == 0 {
                break;
            }
            let mut out = out.lock().unwrap();
            if out.len() < KEEP {
                out.extend_from_slice(&buf[..n]);
            }
        }
    };
    let stdout = child.stdout.take().map(|s| Box::new(s) as Box<_>);
    let stderr = child.stderr.take().map(|s| Box::new(s) as Box<_>);
    let a = stdout.map(|s| pump(s, output.clone()));
    let b = stderr.map(|s| pump(s, output.clone()));
    let (status, _, _) = tokio::join!(
        child.wait(),
        async {
            if let Some(a) = a {
                a.await
            }
        },
        async {
            if let Some(b) = b {
                b.await
            }
        }
    );
    let status = status.map_err(|e| e.to_string())?;
    // It ended: what's left of its group (a child it left running) goes too.
    if let Some(group) = kill.0.take() {
        // SAFETY: as above.
        unsafe { libc::kill(-group, libc::SIGKILL) };
    }
    let bytes = output.lock().unwrap().clone();
    Ok(Ran {
        output: String::from_utf8_lossy(&bytes).to_string(),
        status: status.code(),
    })
}

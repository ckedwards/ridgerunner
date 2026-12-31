//! What the crates' tests share. Only ever a dev-dependency.

use std::path::Path;
use std::process::Command;

/// Writes `text` to `path` as a program the test can run at once.
///
/// A process of its own writes it. Were it written here, a process another
/// test's thread starts meanwhile would hold a copy of the open file from its
/// fork until its exec, and running a file that anything has open for writing
/// fails with "Text file busy".
pub fn write_program(path: &Path, text: &str) {
    let status = Command::new("sh")
        .arg("-c")
        .arg(r#"printf %s "$2" >"$1" && chmod 755 "$1""#)
        .arg("sh")
        .args([path.as_os_str(), text.as_ref()])
        .status()
        .unwrap();
    assert!(status.success(), "writing {}", path.display());
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn a_program_runs_at_once_while_other_threads_start_processes() {
        let dir = std::env::temp_dir().join(format!("testing-program-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        // The threads end when the test does, whether or not it passes.
        let running = Arc::new(());
        for _ in 0..4 {
            let running = Arc::downgrade(&running);
            std::thread::spawn(move || {
                while running.strong_count() > 0 {
                    Command::new("true").status().unwrap();
                }
            });
        }
        for i in 0..200 {
            let program = dir.join(format!("p{i}"));
            write_program(&program, "#!/bin/sh\nprintf '%s' \"it's $1\"\n");
            let out = Command::new(&program).arg("here").output().unwrap();
            assert_eq!(out.stdout, b"it's here");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}

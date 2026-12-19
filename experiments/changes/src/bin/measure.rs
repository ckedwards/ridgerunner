//! Times what the changes view asks of git and of the tree, on a repository.
//!
//! measure <repo> [--base <branch>] [--runs <n>]

use changes_spike::{
    git::{Changes, Mode, Repo},
    tree::Tree,
};
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let repo = Repo::new(
        args.first()
            .expect("measure <repo> [--base <branch>] [--runs <n>]"),
    );
    let flag = |name: &str| {
        args.iter()
            .position(|a| a == name)
            .and_then(|i| args.get(i + 1).cloned())
    };
    let runs: usize = flag("--runs").and_then(|r| r.parse().ok()).unwrap_or(5);
    let base = flag("--base")
        .or_else(|| repo.base_branch())
        .expect("no base branch");
    println!("repository {}, base {base}", repo.path.display());

    let mut tracked = Vec::new();
    let t = time(runs, || tracked = repo.tracked().unwrap());
    let bytes: usize = tracked.iter().map(|p| p.len() + 1).sum();
    println!(
        "tracked     {:>7} files, {} KiB of paths   ls-files {}",
        tracked.len(),
        bytes / 1024,
        t
    );

    let mut last: Option<Changes> = None;
    for mode in Mode::ALL {
        let mut steps: Vec<Vec<Duration>> = Vec::new();
        let mut totals = Vec::new();
        for _ in 0..runs {
            let started = Instant::now();
            let changes = repo.changes(mode, &base, true).unwrap();
            totals.push(started.elapsed());
            for (i, (_, d)) in changes.timings.iter().enumerate() {
                if steps.len() <= i {
                    steps.push(Vec::new());
                }
                steps[i].push(*d);
            }
            last = Some(changes);
        }
        let changes = last.as_ref().unwrap();
        let detail: Vec<String> = changes
            .timings
            .iter()
            .zip(&mut steps)
            .map(|((name, _), samples)| format!("{name} {}", ms(median(samples))))
            .collect();
        println!(
            "{:<11} {:>7} changed   with ls-files, in parallel: {}  ({})",
            mode.name(),
            changes.files.len(),
            spread(&mut totals),
            detail.join(", ")
        );
    }

    // The tree, in Branch mode.
    let changes = last.unwrap();
    let untracked = changes.untracked.clone();
    let all: Vec<String> = tracked.iter().chain(&untracked).cloned().collect();
    let mut tree = None;
    let t = time(runs, || tree = Some(Tree::build(&all, &changes.files)));
    let tree = tree.unwrap();
    println!("tree        {:>7} nodes   build {}", tree.nodes.len(), t);
    let mut rows = Vec::new();
    let t = time(runs, || rows = tree.rows(&HashSet::new(), true));
    println!("changed only {:>6} rows    {}", rows.len(), t);
    let open: HashSet<usize> = (0..tree.nodes.len())
        .filter(|&n| tree.nodes[n].dir)
        .collect();
    let t = time(runs, || rows = tree.rows(&open, false));
    println!("all open    {:>7} rows    {}", rows.len(), t);

    // The biggest file diffs among the first changes, in Branch mode.
    let untracked: HashSet<&String> = untracked.iter().collect();
    let mut sizes: Vec<(usize, Duration, String)> = changes
        .files
        .iter()
        .take(200)
        .map(|file| {
            let started = Instant::now();
            let lines = repo
                .file_diff(&changes, file, untracked.contains(&file.path))
                .unwrap();
            (lines.len(), started.elapsed(), file.path.clone())
        })
        .collect();
    let mut each: Vec<Duration> = sizes.iter().map(|s| s.1).collect();
    sizes.sort_by(|a, b| b.0.cmp(&a.0));
    println!("file diff   {} files: {}", each.len(), spread(&mut each));
    if let Some((lines, took, path)) = sizes.first() {
        println!("  largest   {lines} lines in {} ({path})", ms(*took));
    }
}

fn time(runs: usize, mut f: impl FnMut()) -> String {
    let mut samples = Vec::new();
    for _ in 0..runs {
        let started = Instant::now();
        f();
        samples.push(started.elapsed());
    }
    spread(&mut samples)
}

fn median(samples: &mut [Duration]) -> Duration {
    samples.sort();
    samples[samples.len() / 2]
}

/// The median, and the first run, which finds the file system's caches
/// as the last command left them.
fn spread(samples: &mut [Duration]) -> String {
    let first = samples[0];
    samples.sort();
    format!(
        "{} (first {}, max {})",
        ms(samples[samples.len() / 2]),
        ms(first),
        ms(*samples.last().unwrap())
    )
}

fn ms(d: Duration) -> String {
    format!("{:.1} ms", d.as_secs_f64() * 1000.0)
}

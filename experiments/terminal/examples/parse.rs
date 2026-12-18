//! libghostty-vt alone, no GPUI: how fast does it parse output, and which
//! terminal settings change that? Usage: cargo run --release --example parse
use std::time::Instant;

use libghostty_vt::{Terminal, build_info, mode::Mode};

fn main() {
    println!(
        "libghostty optimize mode: {:?}",
        build_info::optimize_mode().unwrap()
    );
    let mut plain = Vec::new();
    for i in 1..=2_000_000u32 {
        plain.extend_from_slice(format!("{i}\r\n").as_bytes());
    }
    for (name, scrollback, grapheme) in [
        ("default", None, false),
        ("scrollback 10k lines", Some(10_000), false),
        ("grapheme clusters", None, true),
        ("both, as the spike", Some(10_000), true),
    ] {
        let mut t = Terminal::new(120, 40).unwrap();
        if let Some(n) = scrollback {
            t.set_scrollback_max_lines(Some(n)).unwrap();
        }
        t.set_mode(Mode::GRAPHEME_CLUSTER, grapheme).unwrap();
        let started = Instant::now();
        let mut fed = 0;
        for chunk in plain.chunks(64 * 1024) {
            t.vt_write(chunk);
            fed += chunk.len();
            if started.elapsed().as_secs() >= 20 {
                break;
            }
        }
        let secs = started.elapsed().as_secs_f64();
        println!(
            "{name:24} {:6.1} MiB in {secs:6.2} s = {:7.1} MiB/s",
            fed as f64 / 1048576.0,
            fed as f64 / 1048576.0 / secs
        );
    }
}

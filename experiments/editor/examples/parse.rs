//! How long a full tree-sitter parse of a file takes: what the editor pays in
//! the background on opening a file over 256 KiB, and again after each
//! whole-buffer replace.
//!
//! `cargo run --release --example parse -- <file.rs|file.json>...`

use std::time::Instant;

fn main() {
    for path in std::env::args().skip(1) {
        let text = std::fs::read_to_string(&path).expect("read file");
        let language: tree_sitter::Language = if path.ends_with(".json") {
            tree_sitter_json::LANGUAGE.into()
        } else {
            tree_sitter_rust::LANGUAGE.into()
        };
        let mut parser = tree_sitter::Parser::new();
        parser.set_language(&language).expect("language");
        let started = Instant::now();
        let tree = parser.parse(&text, None).expect("parse");
        let elapsed = started.elapsed();
        println!(
            "{path}: {:.1} MiB parsed in {elapsed:.2?} ({:.1} MiB/s), {} nodes",
            text.len() as f64 / 1048576.0,
            text.len() as f64 / 1048576.0 / elapsed.as_secs_f64(),
            tree.root_node().descendant_count(),
        );
    }
}

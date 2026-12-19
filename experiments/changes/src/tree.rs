//! The file tree with each mode's changes on it: every tracked and untracked
//! file, deleted files as ghost entries, and each folder's count of changes
//! below it, so "changed only" is a filter on the same tree.

use crate::git::{Change, Changed};
use std::collections::{HashMap, HashSet};

pub struct Node {
    pub name: String,
    pub parent: Option<usize>,
    pub children: Vec<usize>,
    pub dir: bool,
    pub change: Option<Change>,
    /// Changed files at or below this node.
    pub changed: u32,
}

pub struct Tree {
    pub nodes: Vec<Node>,
}

/// A row of the tree as drawn.
#[derive(Clone, Copy)]
pub struct Row {
    pub node: usize,
    pub depth: u16,
}

impl Tree {
    /// The tree of `files` (tracked and untracked), with `changes` on it.
    /// Deleted files aren't among `files` in every mode, so they're added.
    pub fn build(files: &[String], changes: &[Changed]) -> Self {
        let mut tree = Tree {
            nodes: vec![Node {
                name: String::new(),
                parent: None,
                children: Vec::new(),
                dir: true,
                change: None,
                changed: 0,
            }],
        };
        // Children by name while building; sorted once at the end.
        let mut index: HashMap<(usize, String), usize> = HashMap::new();
        let mut insert = |tree: &mut Tree, path: &str| -> usize {
            let mut at = 0;
            let mut parts = path.split('/').peekable();
            while let Some(part) = parts.next() {
                let dir = parts.peek().is_some();
                at = match index.get(&(at, part.to_string())) {
                    Some(&child) => child,
                    None => {
                        let child = tree.nodes.len();
                        tree.nodes.push(Node {
                            name: part.to_string(),
                            parent: Some(at),
                            children: Vec::new(),
                            dir,
                            change: None,
                            changed: 0,
                        });
                        tree.nodes[at].children.push(child);
                        index.insert((at, part.to_string()), child);
                        child
                    }
                };
            }
            at
        };
        for file in files {
            insert(&mut tree, file);
        }
        for changed in changes {
            let node = insert(&mut tree, &changed.path);
            tree.nodes[node].change = Some(changed.change.clone());
            let mut at = Some(node);
            while let Some(n) = at {
                tree.nodes[n].changed += 1;
                at = tree.nodes[n].parent;
            }
        }
        // Folders first, then by name.
        let order: Vec<(bool, String)> = tree
            .nodes
            .iter()
            .map(|n| (!n.dir, n.name.clone()))
            .collect();
        for node in &mut tree.nodes {
            node.children.sort_by(|a, b| order[*a].cmp(&order[*b]));
        }
        tree
    }

    /// The rows to draw. With all files, folders start closed and
    /// `toggled` holds those opened; with `changed_only`, only what has
    /// changes, folders start open and `toggled` holds those closed.
    pub fn rows(&self, toggled: &HashSet<usize>, changed_only: bool) -> Vec<Row> {
        let mut rows = Vec::new();
        let mut stack: Vec<(usize, u16)> = self.nodes[0]
            .children
            .iter()
            .rev()
            .map(|&c| (c, 0))
            .collect();
        while let Some((node, depth)) = stack.pop() {
            let n = &self.nodes[node];
            if changed_only && n.changed == 0 {
                continue;
            }
            rows.push(Row { node, depth });
            let open = toggled.contains(&node) != changed_only;
            if n.dir && open {
                stack.extend(n.children.iter().rev().map(|&c| (c, depth + 1)));
            }
        }
        rows
    }

    /// The node at `path`, if the tree has it.
    pub fn find(&self, path: &str) -> Option<usize> {
        let mut at = 0;
        for part in path.split('/') {
            at = *self.nodes[at]
                .children
                .iter()
                .find(|&&c| self.nodes[c].name == part)?;
        }
        Some(at)
    }

    pub fn path(&self, mut node: usize) -> String {
        let mut parts = Vec::new();
        while let Some(parent) = self.nodes[node].parent {
            parts.push(self.nodes[node].name.as_str());
            node = parent;
        }
        parts.reverse();
        parts.join("/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changed_only_keeps_changed_paths_and_ghosts() {
        let files = vec![
            "a/x.rs".to_string(),
            "a/y.rs".into(),
            "b/z.rs".into(),
            "top.md".into(),
        ];
        let changes = vec![
            Changed {
                path: "a/y.rs".into(),
                change: Change::Modified,
            },
            Changed {
                path: "c/gone.rs".into(),
                change: Change::Deleted,
            },
        ];
        let tree = Tree::build(&files, &changes);
        let rows = tree.rows(&HashSet::new(), true);
        let paths: Vec<String> = rows.iter().map(|r| tree.path(r.node)).collect();
        assert_eq!(paths, ["a", "a/y.rs", "c", "c/gone.rs"]);
        let all = tree.rows(&HashSet::new(), false);
        assert_eq!(all.len(), 4); // a, b, c, top.md: folders closed
        assert_eq!(tree.nodes[0].changed, 2);
    }
}

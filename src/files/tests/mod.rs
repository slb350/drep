//! Unit tests for the file-target policy.
//!
//! Wired in via `#[cfg(test)] mod tests;` in the parent module. These files
//! were orphaned once — present on disk but reachable by no `mod` declaration,
//! so cargo never compiled them and appending invalid Rust did not fail the
//! build. If you add a file here, declare it in this directory's `mod.rs`.

use std::fs;
use std::path::Path;

mod expand_named;
mod expand_paths;
mod ignored_dir;
mod predicates;
mod walk_targets;

/// Build the test tree from relative names and their contents.
fn build(root: &Path, entries: &[(&str, &str)]) {
    for (rel, body) in entries {
        let path = root.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parents");
        }
        fs::write(&path, body).expect("write file");
    }
}

fn is_scan_targetish(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some("rs" | "py" | "md")
    )
}

//! Hunk queries that decide whether a moved file shows its whole content.
//!
//! git detects renames by default (`diff.renames`), and a pure rename prints a
//! header and no hunk, so a file that moves into review would otherwise be
//! reviewed as nothing at all.

use std::future::Future;
use std::path::Path;

use crate::languages;

use super::GitError;
use super::hunks::{Hunk, moves, parse_unified_diff_where};

/// How a hunk query has git report a file that moved.
#[derive(Clone, Copy)]
pub(super) enum Moves {
    /// As git's configuration says: by default a rename, with a hunk only
    /// where the content changed.
    Detected,
    /// As a new file holding its whole content (`--no-renames`, which turns
    /// copy detection off with it).
    AsContent,
}

impl Moves {
    pub(super) fn flags(self) -> &'static [&'static str] {
        match self {
            Moves::Detected => &[],
            Moves::AsContent => &["--no-renames"],
        }
    }
}

/// Whether moving `from` to `to` leaves `to`'s unchanged lines reviewed.
///
/// They were, when `from` was in the caller's file class and owned by the
/// same language: the content passed review as what it still is. A file that
/// enters the class by a move (`payload.txt` to `payload.py`), or changes
/// language by one (`tool.py` to `tool.sh`), has never been reviewed as what
/// it now is.
fn reviewed_as_moved(from: &Path, to: &Path, wanted: fn(&Path) -> bool) -> bool {
    wanted(from) && languages::same_language(from, to)
}

/// Hunks for the files `wanted` accepts from the diff `diff` runs.
///
/// The diff runs with rename detection first, so a file moved within its
/// language keeps showing only what changed. When a move brings content into
/// review that was never reviewed as what it now is, the diff runs again with
/// moves reported as content: a pure rename prints no hunk at all, and an
/// edited one prints hunks only around its edits, so either way the moved
/// file's unreviewed lines would pass the gate unseen.
///
/// The file-class policy is applied here rather than inside the parser: which
/// files a command reviews is a product decision, and `hunks.rs` answers only
/// "what does this diff say". Same layer, and same signature, as
/// `filter_paths` over `--name-only` output: both queries take the class from
/// their caller, so a command cannot get one of them right and the other
/// wrong.
pub(super) async fn reviewed_hunks<F, Fut>(
    wanted: fn(&Path) -> bool,
    diff: F,
) -> Result<Vec<Hunk>, GitError>
where
    F: Fn(Moves) -> Fut,
    Fut: Future<Output = Result<String, GitError>>,
{
    let detected = diff(Moves::Detected).await?;
    let unreviewed = moves(&detected)
        .iter()
        .any(|moved| wanted(&moved.to) && !reviewed_as_moved(&moved.from, &moved.to, wanted));
    let text = if unreviewed {
        diff(Moves::AsContent).await?
    } else {
        detected
    };
    Ok(parse_unified_diff_where(&text, wanted))
}

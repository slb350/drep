//! Shared fixtures: a temp directory plus a real git repo so each test can
//! exercise one bit of git semantics.

use std::path::Path;

use tokio::process::Command;

use crate::diff::hunks::{Hunk, HunkLine};
use crate::diff::staged_hunks;
use crate::files;

/// Both values of `diff.relative`: git's default, and the setting that names files from the working directory and leaves out the rest.
pub(crate) const RELATIVE: [&str; 2] = ["false", "true"];

/// A git repository rooted at a `tempfile::TempDir`.
///
/// Brings the repo into a state where every test is reproducible on every
/// CI runner: an identity, an initial commit, and the helper methods every
/// test needs to move files in or out of the index. Storing the `TempDir`
/// here (rather than `tempfile::tempdir()` inline) is what makes sure the
/// directory survives for the lifetime of the test.
pub(crate) struct GitRepo {
    pub dir: tempfile::TempDir,
}

impl GitRepo {
    /// `git init` a new directory, configure a local identity, and make one
    /// empty commit so subsequent `--cached`/`HEAD` queries behave like a
    /// real repo.
    pub async fn init() -> Self {
        let repo = Self::init_no_commits();
        repo.commit_all("initial").await;
        repo
    }

    /// `git init` without making any commits — for first-commit tests.
    /// The repo is a working repo, just one without history.
    pub fn init_no_commits() -> Self {
        let dir = tempfile::Builder::new()
            .prefix("drep-diff-test-")
            .tempdir()
            .expect("tempdir");
        crate::test_support::git_init(dir.path());
        Self { dir }
    }

    /// Stage every tracked change and create a commit with `message`.
    ///
    /// Used after each test that wants to advance the branch; tests like
    /// `changed_since_three_dot_does_not_include_base_changes` branch off
    /// this. `--allow-empty` is what lets `init()` create the seed commit
    /// on an empty repository — without it, the very first commit fails
    /// with "nothing to commit, working tree clean" and every test that
    /// depends on a HEAD panics in setup.
    pub async fn commit_all(&self, message: &str) {
        let root = self.dir.path();
        run_in(root, &["add", "."]).await;
        run_in(root, &["commit", "--quiet", "--allow-empty", "-m", message]).await;
    }

    /// Create `branch`, pointing at `HEAD`.
    pub async fn create_branch(&self, branch: &str) {
        run_in(self.dir.path(), &["branch", branch]).await;
    }

    /// Make `branch` the current branch.
    pub async fn checkout(&self, branch: &str) {
        run_in(self.dir.path(), &["checkout", "--quiet", branch]).await;
    }

    pub fn root(&self) -> &Path {
        self.dir.path()
    }
}

/// Run a Git setup command, panicking with its stderr on failure. It starts from `crate::test_support::git`, so it cannot reach the repository of a hook the suite runs under.
pub(crate) async fn run_in<S: AsRef<std::ffi::OsStr> + std::fmt::Debug>(root: &Path, args: &[S]) {
    let mut command = Command::from(crate::test_support::git(root));
    command.args(args);
    let output = command.output().await.expect("spawn git");
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
        panic!("git {args:?} in {} failed: {stderr}", root.display());
    }
}

/// Every added line the gate would review for `path`, in order.
pub(super) fn added_lines(hunks: &[Hunk], path: &str) -> Vec<String> {
    hunks
        .iter()
        .filter(|hunk| hunk.file_path == Path::new(path))
        .flat_map(|hunk| &hunk.lines)
        .filter_map(|line| match line {
            HunkLine::Added(text) => Some(text.clone()),
            HunkLine::Context(_) | HunkLine::Removed(_) => None,
        })
        .collect()
}

pub(super) async fn staged(root: &Path) -> Vec<Hunk> {
    staged_hunks(root, files::is_scan_target)
        .await
        .expect("staged_hunks")
}

#[test]
fn fixture_commits_are_isolated_from_global_hooks() {
    let repo = GitRepo::init_no_commits();
    assert_eq!(
        crate::test_support::git_output(
            repo.root(),
            &["config", "--local", "--get", "core.hooksPath"]
        ),
        ""
    );
}

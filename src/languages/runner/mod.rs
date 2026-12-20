//! Run a project's own deterministic checkers and turn their output into Findings.
//!
//! This is the gating half of analysis. Tool findings are precise - they come
//! from the rules the project itself configured - so they block, while the
//! LLM's semantic findings inform. Keeping the two apart by *source* rather
//! than by severity is what makes the gate calibratable at all.
//!
//! Three states, deliberately distinct:
//!
//! - [`ToolStatus::Ok`] the tool ran; its findings are authoritative.
//! - [`ToolStatus::Skipped`] the project has not configured this tool, so it
//!   has no opinion here. A pass.
//! - [`ToolStatus::Unavailable`] the tool should have run and could not.
//!   **Not** a pass - reporting it as clean is the same "unanalyzed is not
//!   clean" mistake that would let a commit gate rubber-stamp commits.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::Duration;

use tokio::process::Command;
use tokio::time::Instant;

use crate::analysis::findings::Finding;
use crate::languages::spec::{
    DEFAULT_TOOL_TIMEOUT_SECS, DiagnosticsStream, ToolArguments, ToolSpec,
};

mod ancestry;
mod go_packages;
mod markers;
mod narrow;
pub mod parsers;
mod uri;

pub(crate) use parsers::TYPE_CHECK_KIND;
pub use parsers::parse_output;

pub(crate) use ancestry::absolute;
pub(crate) use ancestry::ancestors_within;
pub(crate) use ancestry::lexically_normal;
pub(crate) use markers::configured_marker;
pub use markers::is_configured;
pub(crate) use markers::marker_names_path;
pub(crate) use narrow::joined_reported;
use narrow::retain_requested;

#[cfg(test)]
mod tests;

/// Default ceiling for deterministic tools. Individual tools can extend it
/// when their own execution model includes a legitimate wait, such as Cargo's
/// build-directory lock.
pub const TOOL_TIMEOUT: Duration = Duration::from_secs(DEFAULT_TOOL_TIMEOUT_SECS);

/// Whether a tool ran, declined to run, or failed to.
///
/// The three are distinct because only the third is a problem: `Skipped` is
/// the project exercising a choice, `Unavailable` is drep failing to check
/// something it was supposed to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolStatus {
    /// The tool ran. Its findings are authoritative.
    Ok,
    /// The project has not configured this tool, so it has no opinion here.
    Skipped,
    /// The tool should have run and could not. **Not** a pass.
    Unavailable,
}

/// What happened when one tool was asked to check some files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolOutcome {
    pub tool: &'static str,
    pub status: ToolStatus,
    pub findings: Vec<Finding>,
    pub detail: String,
    pub compilation_succeeded: bool,
    /// Requested files the tool did not check because the project's build excludes them, as given: a `//go:build tools` file, an `x_windows.go` on a Mac. Not failures and not compiled, the same as CI's `go vet ./...` treats them. See [`ToolArguments::GoPackages`].
    pub excluded: Vec<String>,
}

impl ToolOutcome {
    fn skipped(spec: &ToolSpec) -> Self {
        let listed = spec.config_files[..spec.config_files.len().min(3)].join(", ");
        Self::empty(
            spec,
            ToolStatus::Skipped,
            format!("not configured (add one of: {listed})"),
        )
    }

    fn unavailable(spec: &ToolSpec, detail: String) -> Self {
        Self::empty(spec, ToolStatus::Unavailable, detail)
    }

    fn ready(spec: &ToolSpec) -> Self {
        Self::empty(spec, ToolStatus::Ok, "ready".to_owned())
    }

    fn empty(spec: &ToolSpec, status: ToolStatus, detail: String) -> Self {
        Self {
            tool: spec.name,
            status,
            findings: Vec::new(),
            detail,
            compilation_succeeded: false,
            excluded: Vec::new(),
        }
    }
}

/// The tool produced output we could not parse.
///
/// Raised rather than swallowed: unparseable output means we do not know
/// whether the file is clean, and guessing "clean" is the failure this module
/// exists to prevent.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{0}")]
pub struct ToolOutputError(pub String);

/// Whether a path is a regular file that the OS will execute.
///
/// `pub(crate)` because `cli::init` needs the same answer when it decides
/// whether a git hook will actually run - git ignores a non-executable hook
/// silently, which is the same class of failure this function was written for.
/// Two definitions of "executable" that could disagree is exactly the bug.
///
/// One function with the `cfg` inside its body, not two cfg-gated
/// definitions. Two definitions means the inactive one is unreachable on
/// this platform, so every mutation of it survives by construction and
/// shows up as an untestable finding in `cargo mutants`. This way the
/// mutation lands in code the tests actually run.
pub(crate) fn is_executable(path: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        match path.metadata() {
            Ok(meta) => meta.is_file() && meta.permissions().mode() & 0o111 != 0,
            Err(_) => false,
        }
    }
    // Windows has no executable bit; existence is the only signal there is.
    #[cfg(not(unix))]
    {
        path.is_file()
    }
}

/// Find the executable for a tool, preferring the project's own copy.
///
/// Repo-local first so a project is checked by the version its CI runs -
/// `node_modules/.bin/eslint` rather than whatever happens to be installed
/// globally, which may resolve plugins differently or not at all.
///
/// A path that exists but is not executable is **skipped**, not failed -
/// half-installed shims on `PATH` would otherwise block a tool that
/// happens to be on PATH under the same name.
pub fn resolve_tool(spec: &ToolSpec, root: &Path) -> Option<PathBuf> {
    resolve_tool_in(spec, root, std::env::var_os("PATH").as_deref())
}

/// `resolve_tool`, against an explicit `PATH` value. See [`which_first_in`]
/// for why this seam exists.
pub(crate) fn resolve_tool_in(
    spec: &ToolSpec,
    root: &Path,
    path: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    resolve_tool_at(spec, root, root, path)
}

/// Resolve a tool for a configured workspace, allowing dependencies hoisted
/// to any ancestor up to the repository root.
fn resolve_tool_at(
    spec: &ToolSpec,
    repository_root: &Path,
    workspace_root: &Path,
    path: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    if !spec.local_paths.is_empty() {
        for directory in ancestors_within(workspace_root, repository_root) {
            for relative in spec.local_paths {
                let candidate = directory.join(relative);
                if is_executable(&candidate) {
                    return Some(candidate);
                }
            }
        }
    }

    // `first()`, not `[0]`. A `ToolSpec` with an empty `command` is a
    // definitions bug, but this function is documented never to panic and a
    // panic here would take the whole gate down rather than reporting the
    // tool unavailable.
    let name = spec.command.first()?;
    which_first_in(name, path?)
}

/// Look up `command` on PATH; `std::process::Command` does not expose this
/// resolution directly.
///
/// Crucially checks executability, not just existence: a half-installed
/// shim on PATH that is not executable would otherwise be reported as `Ok`
/// by `tool_status` only to fail when `run_tool` actually executed it.
/// Using the same `is_executable` helper the repo-local branch uses keeps
/// the two paths consistent — a path that passes one is rejected by the
/// other is the bug this guard exists to prevent.
/// `which_first`, against an explicit `PATH` value.
///
/// Split out so tests can exercise PATH lookup without mutating the process
/// environment. `std::env::set_var` is `unsafe` in edition 2024 because any
/// other thread reading the environment concurrently is a data race - and
/// these tests run beside ones that spawn `git`, which reads `PATH` to find
/// it. A test-local mutex cannot fix that: it excludes other tests that take
/// the same mutex, not every reader in the process. Passing the value in
/// removes the shared mutable state instead of guarding it.
fn which_first_in(command: &str, path: &std::ffi::OsStr) -> Option<PathBuf> {
    for dir in std::env::split_paths(path) {
        let candidate = dir.join(command);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Per-run memoization of the nearest configured ancestor for each file within
/// one repository root, avoiding redundant `stat`/`read_dir` walks during
/// `check` and `doctor` planning.
///
/// Looking along each file's ancestor chain avoids both monorepo blind spots
/// and accidental discovery in unrelated dependency/build directories.
pub(crate) struct ConfigCache {
    repository_root: PathBuf,
    roots: std::collections::HashMap<(&'static [&'static str], PathBuf), Option<PathBuf>>,
}

impl ConfigCache {
    pub(crate) fn new(repository_root: &Path) -> Self {
        Self {
            repository_root: absolute(repository_root),
            roots: std::collections::HashMap::new(),
        }
    }

    pub(crate) fn configuration_root(&mut self, spec: &ToolSpec, file: &Path) -> Option<PathBuf> {
        let file = if file.is_absolute() {
            file.to_path_buf()
        } else {
            self.repository_root.join(file)
        };
        let parent = file.parent()?;
        let key = (spec.config_files, parent.to_path_buf());
        if let Some(cached) = self.roots.get(&key) {
            return cached.clone();
        }
        let found = ancestors_within(parent, &self.repository_root)
            .into_iter()
            .find(|directory| is_configured(spec, directory));
        self.roots.insert(key, found.clone());
        found
    }
}

/// Whether this tool will run here, without running it.
///
/// The single derivation of eligibility, so `drep doctor` reports exactly
/// what `drep check` will do. Deriving it twice means doctor confidently
/// says "ready" for a tool check then skips - the failure doctor exists
/// to prevent.
pub fn tool_status(spec: &ToolSpec, root: &Path) -> ToolOutcome {
    tool_status_at(spec, root, root)
}

/// Run one deterministic tool over some files.
///
/// Never returns an error and never panics for an absent or failing tool;
/// that is reported as [`ToolStatus::Unavailable`] so the caller can surface
/// it rather than mistake it for a clean result.
pub async fn run_tool(spec: &ToolSpec, root: &Path, files: &[String]) -> ToolOutcome {
    run_tool_at(spec, root, root, files).await
}

/// Run a tool from one configured workspace, resolving hoisted executables
/// through the repository root.
pub(crate) async fn run_tool_at(
    spec: &ToolSpec,
    repository_root: &Path,
    workspace_root: &Path,
    files: &[String],
) -> ToolOutcome {
    let (executable, marker) = match eligible_executable(spec, repository_root, workspace_root) {
        Ok(found) => found,
        Err(outcome) => return outcome,
    };

    // Absolutised before spawning. `resolve_tool` returns `root.join(relative)`
    // for a repo-local hit, and the child gets `current_dir(root)` below - so a
    // relative `root` like "repo" produced "repo/node_modules/.bin/eslint"
    // resolved *from* "repo", i.e. "repo/repo/node_modules/...". It works today
    // only because the CLI passes "." and the tests pass absolute temp dirs.
    let executable = if executable.is_relative() {
        std::env::current_dir()
            .map(|cwd| cwd.join(&executable))
            .unwrap_or(executable)
    } else {
        executable
    };

    let mut args: Vec<String> = Vec::with_capacity(spec.command.len() + files.len() + 2);
    args.extend(spec.command[1..].iter().map(|s| (*s).to_owned()));
    // A tool that will not look for its own config gets handed the one
    // `config_files` found - through the same lookup that decided the tool was
    // configured at all, so the two cannot disagree about what counts.
    if let Some(flag) = spec.config_flag {
        args.push(flag.to_owned());
        args.push(marker);
    }
    // One ceiling for the whole tool: `go list` and `go vet` share it rather than getting one each.
    let deadline = Instant::now() + Duration::from_secs(spec.timeout_secs);
    let mut excluded = Vec::new();
    let mut directories = Vec::new();
    match spec.arguments {
        ToolArguments::Files => args.extend(file_arguments(files)),
        ToolArguments::Project => {}
        ToolArguments::GoPackages => {
            let plan = match go_packages::plan(&executable, workspace_root, files, deadline).await {
                Ok(plan) => plan,
                Err(detail) => return ToolOutcome::unavailable(spec, detail),
            };
            // See `ToolArguments::GoPackages`: a load error aborts the whole vet call, so it is the answer.
            if !plan.load_errors.is_empty() {
                return ToolOutcome {
                    findings: plan.load_errors,
                    excluded: plan.excluded,
                    ..ToolOutcome::empty(
                        spec,
                        ToolStatus::Ok,
                        "a package failed to load".to_owned(),
                    )
                };
            }
            if plan.directories.is_empty() {
                return ToolOutcome {
                    excluded: plan.excluded,
                    ..ToolOutcome::empty(
                        spec,
                        ToolStatus::Skipped,
                        "the build excludes every file".to_owned(),
                    )
                };
            }
            args.extend(plan.directories.iter().cloned());
            directories = plan.directories;
            excluded = plan.excluded;
        }
    }

    let mut outcome = execute(
        spec,
        &executable,
        &args,
        workspace_root,
        files,
        &directories,
        deadline,
    )
    .await;
    outcome.excluded = excluded;
    outcome
}

/// Spawn `executable` with `args` from `workspace_root` and read its diagnostics into an outcome for `files`. `directories` are the package directories a [`ToolArguments::GoPackages`] tool was handed, as `./dir`, and empty for any other.
async fn execute(
    spec: &ToolSpec,
    executable: &Path,
    args: &[String],
    workspace_root: &Path,
    files: &[String],
    directories: &[String],
    deadline: Instant,
) -> ToolOutcome {
    let output = match run_bounded(executable, args, workspace_root, deadline).await {
        Ok(output) => output,
        Err(Bounded::Failed(err)) => {
            return ToolOutcome::unavailable(
                spec,
                format!("{} could not be executed: {err}", spec.name),
            );
        }
        Err(Bounded::TimedOut) => {
            let context = spec.timeout_context.unwrap_or_default();
            return ToolOutcome::unavailable(
                spec,
                format!(
                    "{} timed out after {}s{context}",
                    spec.name, spec.timeout_secs
                ),
            );
        }
    };

    // The exit code alone is not a verdict: ruff/eslint/clippy exit non-zero
    // *because* they found issues, and that is the success path. But it is not
    // irrelevant either. A tool that exits non-zero having produced no
    // diagnostics at all did not run - a bad config, a crash, a bad
    // invocation - and reporting that as `Ok` with zero findings is precisely
    // the "unavailable is not a pass" failure this module exists to prevent.
    // So the rule is the conjunction: non-zero AND nothing on the diagnostics
    // stream. For the skipping parsers the conjunction needs a second form:
    // they drop lines they do not recognise by design, so a run whose every
    // diagnostic is of a shape they do not know - an SDK error such as
    // MSBuild's position-less `x.csproj : error NETSDK1004`, a rejected tsc
    // option - parses as zero findings on a *non-empty* stream, invisible to
    // the first form. The JSON-shaped parsers error on such output instead,
    // which is already `Unavailable`.
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let (diagnostics, other) = match spec.diagnostics_stream {
        DiagnosticsStream::Stderr => (stderr.as_ref(), stdout.as_ref()),
        DiagnosticsStream::Stdout => (stdout.as_ref(), stderr.as_ref()),
    };

    let parse_result = parse_output(
        spec,
        diagnostics,
        files.first().map(String::as_str).unwrap_or(""),
    );
    let compilation_succeeded = spec.establishes_compilation && output.status.success();
    match parse_result {
        Ok(findings)
            if findings.is_empty() && !output.status.success() && diagnostics.trim().is_empty() =>
        {
            // Exited non-zero, said nothing on the stream we read for
            // diagnostics, and produced no findings. Whatever it did, it did
            // not check the files. The other stream usually carries the real
            // error, so it becomes the detail.
            ToolOutcome::unavailable(
                spec,
                format!(
                    "{} exited {} without producing diagnostics: {}",
                    spec.name,
                    exit_word(&output.status),
                    stream_detail(other)
                ),
            )
        }
        Ok(findings)
            if findings.is_empty()
                && !output.status.success()
                && spec.output_format.skips_unmatched_input() =>
        {
            // Exited non-zero and every line it did produce was dropped by a
            // parser that skips what it cannot match: the run failed in a
            // shape the parser does not know. The unmatched lines are the
            // diagnostic, so they become the detail.
            ToolOutcome::unavailable(
                spec,
                format!(
                    "{} exited {} without a recognisable diagnostic: {}",
                    spec.name,
                    exit_word(&output.status),
                    stream_detail(diagnostics)
                ),
            )
        }
        Ok(findings) => ToolOutcome {
            tool: spec.name,
            status: ToolStatus::Ok,
            findings: retain_requested(spec, findings, files, directories, workspace_root),
            detail: stream_detail(other),
            compilation_succeeded,
            excluded: Vec::new(),
        },
        Err(err) => ToolOutcome::unavailable(
            spec,
            format!("{err}. other stream: {}", stream_detail(other)),
        ),
    }
}

/// Why [`run_bounded`] produced no output.
pub(super) enum Bounded {
    /// The process could not be spawned, or its streams could not be read.
    Failed(std::io::Error),
    /// The process was still running at the deadline, and was killed.
    TimedOut,
}

/// Run `program` with `args` from `cwd`, stdin closed and both streams captured, killing it if it is still running at `deadline`.
///
/// `wait_with_output` drains both pipes into buffers before returning, and rejects on any IO error from the spawn or the read. `kill_on_drop` is what kills the process when the deadline drops that future.
pub(super) async fn run_bounded(
    program: impl AsRef<OsStr>,
    args: impl IntoIterator<Item = impl AsRef<OsStr>>,
    cwd: &Path,
    deadline: Instant,
) -> Result<Output, Bounded> {
    let mut command = Command::new(program);
    command.args(args);
    command.current_dir(cwd);
    command.stdin(Stdio::null());
    command.stdout(Stdio::piped());
    command.stderr(Stdio::piped());
    command.kill_on_drop(true);
    let child = command.spawn().map_err(Bounded::Failed)?;
    match tokio::time::timeout_at(deadline, child.wait_with_output()).await {
        Ok(result) => result.map_err(Bounded::Failed),
        Err(_) => Err(Bounded::TimedOut),
    }
}

/// The files a [`ToolArguments::Files`] tool is handed.
///
/// A repository can contain a file whose name begins with `-`, and every checker here would read `--fix` as an option rather than a path. A leading `@` is the same hazard by another route: checkstyle (picocli) and ktlint (Clikt) expand `@name` into the contents of `name` by default, so a committed `@Evil.java` beside an `Evil.java` holding `-x Real -x @` excluded every other file in the batch and the tool exited clean. `--` is the conventional guard but is not universally supported across the registered tools, whereas a `./` prefix is unambiguous to any argument parser and leaves ordinary paths untouched. A Go package directory already carries one.
fn file_arguments(files: &[String]) -> impl Iterator<Item = String> + '_ {
    files.iter().map(|f| {
        if f.starts_with(['-', '@']) {
            format!("./{f}")
        } else {
            f.clone()
        }
    })
}

pub(crate) fn tool_status_at(
    spec: &ToolSpec,
    repository_root: &Path,
    workspace_root: &Path,
) -> ToolOutcome {
    match eligible_executable(spec, repository_root, workspace_root) {
        Ok(_) => ToolOutcome::ready(spec),
        Err(outcome) => outcome,
    }
}

fn eligible_executable(
    spec: &ToolSpec,
    repository_root: &Path,
    workspace_root: &Path,
) -> Result<(PathBuf, String), ToolOutcome> {
    let Some(marker) = configured_marker(spec, workspace_root) else {
        return Err(ToolOutcome::skipped(spec));
    };
    if let Some(executable) = resolve_tool_at(
        spec,
        repository_root,
        workspace_root,
        std::env::var_os("PATH").as_deref(),
    ) {
        return Ok((executable, marker));
    }
    let looked = if spec.local_paths.is_empty() {
        "PATH".to_owned()
    } else if absolute(repository_root) == absolute(workspace_root) {
        format!("{}, then PATH", spec.local_paths.join(", "))
    } else {
        format!(
            "{} from {} through {}, then PATH",
            spec.local_paths.join(", "),
            workspace_root.display(),
            repository_root.display()
        )
    };
    Err(ToolOutcome::unavailable(
        spec,
        format!("configured but not found (looked in {looked})"),
    ))
}

/// One of a tool's own streams, bounded for the `detail` field.
///
/// `crate::text::excerpt` is the single bounding of text drep did not write,
/// and a tool's stdout and stderr are exactly that: they reach a terminal
/// through `doctor` and through the failure block, so an escape sequence in
/// them must be stripped rather than passed through. The predecessor here
/// bounded *bytes* and stripped nothing, which is the second copy that rule
/// exists to prevent.
///
/// The empty case is the one thing `excerpt` cannot answer for this caller.
/// A clean run's other stream is legitimately empty and `detail` is then the
/// empty string; `excerpt` returns `<nothing>`, which is right for a quoted
/// model response and wrong for a field `doctor` prints after a colon.
pub(crate) fn stream_detail(stream: &str) -> String {
    let trimmed = stream.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    crate::text::excerpt(trimmed, DETAIL_MAX_CHARS)
}

/// How much of a tool's stream reaches the `detail` field.
const DETAIL_MAX_CHARS: usize = 200;

/// How a process ended, for a diagnostic sentence.
///
/// Shared by the two `Unavailable` arms below so the signal wording has one
/// definition rather than one per arm.
fn exit_word(status: &std::process::ExitStatus) -> String {
    status
        .code()
        .map_or("by signal".to_owned(), |code| code.to_string())
}

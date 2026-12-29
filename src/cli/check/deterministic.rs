//! The deterministic layer of `drep check`.
//!
//! Every configured tool runs once per workspace, over the files it owns. The two join operations that have to live here:
//!
//! - **Tool → files**: a `ToolStatus::Unavailable` outcome is per-tool, but
//!   `CheckOutcome::failures` is per-file. The mapping is built once,
//!   keyed by `(workspace, tool)`, so every file in the batch gets the same
//!   `ToolUnavailable` reason. The orchestrator unions this into the LLM
//!   layer's failures.
//! - **Skipped vs. Unavailable**: a tool that is not configured for the
//!   project is `Skipped` and contributes nothing — it never appears in
//!   `failures`. A tool that is configured but cannot run is `Unavailable`
//!   and contributes one failure per file.
//!
//! Tool invocation is batched, not per-file: a project with twenty Python
//! files would otherwise pay twenty `ruff` process starts. The batch lives
//! in `run_tool`; this module just decides which files to pass.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

use futures::stream::{self, StreamExt};

use crate::analysis::findings::Finding;
use crate::analysis::result::FailureReason;
use crate::cli::check::input::Work;
use crate::languages;
use crate::languages::runner;
use crate::languages::spec::ToolSpec;

mod changes;

const TOOL_PROCESS_CONCURRENCY: usize = 4;

/// Run every configured deterministic tool against the work set and return
/// its findings.
///
/// `failures` is filled in place: every file in a batch whose tool ran with
/// `ToolStatus::Unavailable` lands there with a `FailureReason::ToolUnavailable`.
/// The orchestrator unions this with the LLM layer's failures; the first
/// reason wins on a key collision, matching `AnalysisResult::merge`.
pub async fn run(
    work: &Work,
    root: &Path,
) -> (
    Vec<Finding>,
    BTreeMap<PathBuf, FailureReason>,
    BTreeSet<PathBuf>,
) {
    let mut failures: BTreeMap<PathBuf, FailureReason> = BTreeMap::new();
    let check_missing = !work.uncommitted.is_empty() || !work.index_only.is_empty();
    let (tasks, unconfigured) = plan_tasks(work, root, check_missing);
    // In staged and branch modes a linter reads the working tree, so a task
    // that would read content the reviewed commit does not hold is refused
    // rather than run: each of its files fails with the differing paths named,
    // and the commit is not waved through on a lint of code it does not
    // contain. With no uncommitted paths - the ordinary case, and paths mode -
    // this changes nothing.
    let tasks = if check_missing {
        changes::runnable(tasks, unconfigured, work, root, &mut failures)
    } else {
        tasks
    };
    let (serial, parallel): (Vec<_>, Vec<_>) = tasks
        .into_iter()
        .partition(|task| task.spec.serial_in_repository);
    let parallel = stream::iter(parallel)
        .map(|task| run_one(task, root))
        .buffer_unordered(TOOL_PROCESS_CONCURRENCY)
        .collect::<Vec<_>>();
    let serial = async {
        let mut outcomes = Vec::with_capacity(serial.len());
        for task in serial {
            outcomes.push(run_one(task, root).await);
        }
        outcomes
    };
    let (mut outcomes, serial_outcomes) = tokio::join!(parallel, serial);
    outcomes.extend(serial_outcomes);
    let mut findings = Vec::new();
    let mut compiled = BTreeSet::new();
    for (outcome, files) in outcomes {
        merge_outcome(outcome, files, &mut failures, &mut findings, &mut compiled);
    }
    (findings, failures, compiled)
}

/// One deterministic-tool invocation: the spec and the files it should be
/// invoked with. The tool name is on the spec, so it is not duplicated here.
pub(super) struct PlannedTask {
    pub(super) spec: &'static ToolSpec,
    pub(super) workspace_root: PathBuf,
    pub(super) files: Vec<PlannedFile>,
}

/// Files in one directory whose tool found no configured workspace on disk.
///
/// Ordinarily dropped - an unconfigured project has not opted into the tool.
/// Kept here because in staged mode the marker may be missing from the
/// working tree while the committing index still holds it, and silently
/// skipping the file then reports as clean a file the commit's own
/// configuration would have linted.
struct Unconfigured {
    spec: &'static ToolSpec,
    parent: PathBuf,
    files: Vec<PathBuf>,
}

pub(super) struct PlannedFile {
    pub(super) original: PathBuf,
    pub(super) absolute: PathBuf,
    pub(super) argument: String,
}

/// Run one planned task and return its outcome alongside the files it was
/// given. The files list is moved back out so the caller can map the
/// outcome back to per-file failures without re-borrowing.
pub(super) async fn run_one(task: PlannedTask, root: &Path) -> (runner::ToolOutcome, Vec<PathBuf>) {
    let PlannedTask {
        spec,
        workspace_root,
        files,
        ..
    } = task;
    let mut arguments = Vec::with_capacity(files.len());
    let mut originals = Vec::with_capacity(files.len());
    let mut original_by_absolute = BTreeMap::new();
    for file in files {
        arguments.push(file.argument);
        originals.push(file.original.clone());
        original_by_absolute.insert(file.absolute, file.original);
    }
    let mut outcome = runner::run_tool_at(spec, root, &workspace_root, &arguments).await;
    // A file the build excludes leaves the batch: no tool looked at it, so it can neither fail nor count as compiled.
    let excluded: BTreeSet<&String> = outcome.excluded.iter().collect();
    let originals: Vec<PathBuf> = arguments
        .iter()
        .zip(originals)
        .filter(|(argument, _)| !excluded.contains(argument))
        .map(|(_, original)| original)
        .collect();
    // The canonical index is the second spelling `retain_requested` also
    // compares: a tool deriving paths from its own resolved cwd answers
    // through symlinks drep left alone. It is built on the first finding that
    // misses in exact form, because under an ordinary checkout none ever does
    // and resolving every planned file up front spends a `realpath` each to
    // answer a question nothing asks.
    let mut original_by_canonical: Option<BTreeMap<PathBuf, PathBuf>> = None;
    let mut root_prefix: Option<PathBuf> = None;
    for finding in &mut outcome.findings {
        let joined = runner::joined_reported(&workspace_root, &finding.file_path);
        let original = match original_by_absolute.get(&joined) {
            Some(original) => Some(original),
            None => joined.canonicalize().ok().and_then(|resolved| {
                original_by_canonical
                    .get_or_insert_with(|| {
                        original_by_absolute
                            .iter()
                            .filter_map(|(absolute, original)| {
                                Some((absolute.canonicalize().ok()?, original.clone()))
                            })
                            .collect()
                    })
                    .get(&resolved)
            }),
        };
        finding.file_path = match original {
            Some(original) => original.to_string_lossy().into_owned(),
            // A type-check failure can name a file nobody asked about. The tool spelled it from the workspace, which `configuration_root` built from the absolute, lexically normal root, so it is respelled from that same root, where the caller's own paths start.
            None => {
                let normal = runner::lexically_normal(&joined);
                let prefix = root_prefix
                    .get_or_insert_with(|| runner::lexically_normal(&runner::absolute(root)));
                normal
                    .strip_prefix(prefix)
                    .unwrap_or(&normal)
                    .to_string_lossy()
                    .into_owned()
            }
        };
    }
    (outcome, originals)
}

/// Plan the per-tool, per-workspace batches, alongside the (tool, directory)
/// groups that found no configured workspace.
///
/// Keyed by `(tool, workspace_root)` rather than per-language: a tool shared by
/// multiple languages in the same workspace (such as `eslint` across JS/TS/Vue/
/// Svelte or `cppcheck` across C/C++) spawns once with all matching files
/// instead of paying repeated cold starts.
///
/// Keep unconfigured groups only when the reviewed tree differs from
/// disk. Files beside one another share the same missing marker checks.
fn plan_tasks(
    work: &Work,
    root: &Path,
    check_missing: bool,
) -> (Vec<PlannedTask>, Vec<Unconfigured>) {
    // The bucketing itself is `languages::group_by_language`, so `doctor` and
    // `check` cannot disagree about which languages a repository contains -
    // doctor's whole job is to predict what check will do. What stays here is
    // only the part specific to this layer: reading one path per file out of
    // its hunks, and fanning each bucket out across that language's tools.
    //
    // `lint_only` is folded in alongside. A file too large for the LLM still
    // has a path, and these tools read the file themselves - excluding it
    // would silence ruff on a file purely because the model could not read it.
    let paths: Vec<&Path> = work
        .by_file
        .iter()
        .filter_map(|hunks| hunks.first())
        .map(|hunk| hunk.file_path.as_path())
        .chain(work.lint_only.iter().map(PathBuf::as_path))
        .collect();

    let repository_root = runner::absolute(root);
    let mut config_cache = runner::ConfigCache::new(&repository_root);
    let mut tasks: Vec<PlannedTask> = Vec::new();
    let mut task_index: HashMap<(*const ToolSpec, PathBuf), usize> = HashMap::new();
    let mut unconfigured = Vec::new();
    for (language, files) in languages::group_by_language(&paths) {
        for &spec in language.tools {
            let mut missing = HashMap::<PathBuf, Vec<PathBuf>>::new();
            for file in &files {
                let absolute = repository_root.join(file);
                let Some(workspace_root) = config_cache.configuration_root(spec, &absolute) else {
                    if check_missing && let Some(parent) = absolute.parent() {
                        missing
                            .entry(parent.to_path_buf())
                            .or_default()
                            .push((*file).to_path_buf());
                    }
                    continue;
                };
                let Ok(relative) = absolute.strip_prefix(&workspace_root) else {
                    continue;
                };
                let argument = relative.to_string_lossy().into_owned();
                let planned = PlannedFile {
                    original: (*file).to_path_buf(),
                    absolute,
                    argument,
                };
                let key = (std::ptr::from_ref(spec), workspace_root);
                if let Some(&idx) = task_index.get(&key) {
                    tasks[idx].files.push(planned);
                } else {
                    let idx = tasks.len();
                    let workspace_root = key.1.clone();
                    task_index.insert(key, idx);
                    tasks.push(PlannedTask {
                        spec,
                        workspace_root,
                        files: vec![planned],
                    });
                }
            }
            unconfigured.extend(missing.into_iter().map(|(parent, files)| Unconfigured {
                spec,
                parent,
                files,
            }));
        }
    }
    (tasks, unconfigured)
}

/// Apply one tool outcome: append findings, and — for `Unavailable` —
/// record the per-file failure the orchestrator's exit-2 contract rests on.
pub(super) fn merge_outcome(
    outcome: runner::ToolOutcome,
    files: Vec<PathBuf>,
    failures: &mut BTreeMap<PathBuf, FailureReason>,
    findings: &mut Vec<Finding>,
    compiled: &mut BTreeSet<PathBuf>,
) {
    if outcome.compilation_succeeded {
        compiled.extend(files.iter().cloned());
    }
    match outcome.status {
        runner::ToolStatus::Ok => {
            findings.extend(outcome.findings);
        }
        runner::ToolStatus::Skipped => {
            // The project has no opinion here. Nothing to do.
        }
        runner::ToolStatus::Unavailable => {
            let reason = FailureReason::ToolUnavailable {
                tool: outcome.tool.to_owned(),
                detail: outcome.detail,
            };
            fail_all(files, &reason, failures);
        }
    }
}

/// Record `reason` for every one of `files`, the first reason winning on a collision as everywhere in the orchestrator.
fn fail_all(
    files: impl IntoIterator<Item = PathBuf>,
    reason: &FailureReason,
    failures: &mut BTreeMap<PathBuf, FailureReason>,
) {
    for file in files {
        failures.entry(file).or_insert_with(|| reason.clone());
    }
}

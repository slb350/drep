//! Refuse deterministic tools when the checkout differs from the reviewed tree.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::{PlannedTask, Unconfigured, fail_all};
use crate::analysis::result::FailureReason;
use crate::cli::check::input::Work;
use crate::languages::spec::ToolSpec;
use crate::languages::{matches_extension, runner};

/// Keep the first refusal per file, in planning order. A configured tool's
/// refusal takes precedence over a missing marker for another tool.
pub(super) fn runnable(
    tasks: Vec<PlannedTask>,
    unconfigured: Vec<Unconfigured>,
    work: &Work,
    root: &Path,
    failures: &mut BTreeMap<PathBuf, FailureReason>,
) -> Vec<PlannedTask> {
    let base = runner::absolute(root);
    let differing = differing_paths(&base, &work.uncommitted);
    let index_only = differing_paths(&base, &work.index_only);
    let mut dirty = Changes::new(&differing);
    let mut sparse = Changes::new(&index_only);
    let mut runnable = Vec::new();
    for task in tasks {
        let paths = task_uncommitted_reads(&task, &base, &mut dirty, &mut sparse);
        if paths.is_empty() {
            runnable.push(task);
        } else {
            let reason = FailureReason::UncommittedChanges {
                tool: task.spec.name.to_owned(),
                paths,
            };
            fail_all(
                task.files.into_iter().map(|file| file.original),
                &reason,
                failures,
            );
        }
    }
    // A marker missing from disk may still configure the file in the index.
    for group in unconfigured {
        let directories = runner::ancestors_within(&group.parent, &base);
        // Keep one entry per source, even when a sparse marker also
        // differs from the branch tip.
        let mut paths = dirty.markers(group.spec, &directories);
        paths.extend(sparse.markers(group.spec, &directories));
        if !paths.is_empty() {
            paths.sort();
            let reason = FailureReason::UncommittedChanges {
                tool: group.spec.name.to_owned(),
                paths,
            };
            fail_all(group.files, &reason, failures);
        }
    }
    runnable
}

/// One uncommitted path, as the user names it (which a failure reports) and
/// as a lexically normal absolute path (which the comparisons use). Named
/// from a subdirectory, an entry climbs with `..`, which a plain join leaves
/// in place.
///
/// Marker matching uses lexical paths even for deleted targets. Only a
/// tool reading its batch directly needs the additional canonical match.
struct Differing {
    absolute: PathBuf,
    named: PathBuf,
    canonical: OnceLock<Option<PathBuf>>,
}

impl Differing {
    fn canonical(&self) -> Option<&PathBuf> {
        self.canonical
            .get_or_init(|| self.absolute.canonicalize().ok())
            .as_ref()
    }
}

/// Group changes by lexical parent once. Sibling packages share most of
/// their ancestors, including any missing or dangling configuration links.
/// Cache those probes for this plan only, keyed by the tool's marker list.
struct Changes<'a> {
    paths: &'a [Differing],
    by_parent: HashMap<&'a Path, Vec<&'a Differing>>,
    markers: HashMap<&'static [&'static str], HashMap<PathBuf, Vec<&'a Path>>>,
}

impl<'a> Changes<'a> {
    fn new(paths: &'a [Differing]) -> Self {
        let mut by_parent = HashMap::<_, Vec<_>>::new();
        for path in paths {
            if let Some(parent) = path.absolute.parent() {
                by_parent.entry(parent).or_default().push(path);
            }
        }
        Self {
            paths,
            by_parent,
            markers: HashMap::new(),
        }
    }

    fn markers<'d>(
        &mut self,
        spec: &ToolSpec,
        directories: impl IntoIterator<Item = &'d PathBuf>,
    ) -> Vec<PathBuf> {
        if self.paths.is_empty() {
            return Vec::new();
        }
        let cache = self.markers.entry(spec.config_files).or_default();
        let mut paths = Vec::new();
        for directory in directories {
            let matches = match cache.get(directory) {
                Some(hits) => hits,
                None => cache
                    .entry(directory.clone())
                    .or_insert_with_key(|dir| markers_in(&self.by_parent, spec, dir)),
            };
            paths.extend_from_slice(matches);
        }
        paths.sort_unstable();
        paths.dedup();
        paths.into_iter().map(Path::to_path_buf).collect()
    }
}

/// Look up a nested marker in its actual parent (e.g. config/checkstyle/).
/// Follow literal links lexically, since canonicalization loses a deleted
/// target. A glob identifies directory entries, never a link to follow.
fn markers_in<'a>(
    by_parent: &HashMap<&Path, Vec<&'a Differing>>,
    spec: &ToolSpec,
    directory: &Path,
) -> Vec<&'a Path> {
    let mut paths = Vec::new();
    let mut targets = HashSet::new();
    for name in spec.config_files {
        if let Some(extension) = runner::marker_glob_extension(name) {
            if let Some(entries) = by_parent.get(directory) {
                for entry in entries {
                    if matches_extension(&entry.absolute, extension) {
                        paths.push(entry.named.as_path());
                    }
                }
            }
            continue;
        }
        let mut marker = directory.join(name);
        loop {
            if let Some(entries) = marker.parent().and_then(|p| by_parent.get(p)) {
                for entry in entries {
                    if entry.absolute == marker {
                        paths.push(entry.named.as_path());
                    }
                }
            }
            let Ok(target) = std::fs::read_link(&marker) else {
                break;
            };

            marker = runner::lexically_normal(&match marker.parent() {
                Some(parent) => parent.join(target),
                None => target,
            });
            if !targets.insert(marker.clone()) {
                break;
            }
        }
    }
    paths
}

/// The uncommitted paths in the order `uncommitted` holds them, which is
/// sorted, so every subset taken from them is too.
fn differing_paths(base: &Path, uncommitted: &BTreeSet<PathBuf>) -> Vec<Differing> {
    uncommitted
        .iter()
        .map(|named| Differing {
            absolute: runner::lexically_normal(&base.join(named)),
            named: named.clone(),
            canonical: OnceLock::new(),
        })
        .collect()
}

/// The paths among `differing` that `reads` accepts, as the user names them,
/// sorted.
fn named_where<'a>(
    differing: &'a [Differing],
    reads: impl Fn(&Differing) -> bool + 'a,
) -> impl Iterator<Item = PathBuf> {
    differing
        .iter()
        .filter(move |path| reads(path))
        .map(|path| path.named.clone())
}

/// The differing paths `task` would read, as the user names them, sorted.
///
/// A tool that reads beyond the files it is given (`ToolSpec::reads_other_sources`:
/// every whole-project tool, and ShellCheck following `source`, eslint and
/// cppcheck following imports and includes) is refused by any uncommitted
/// path: a path dependency, an import or a sourced helper can sit anywhere in
/// the repository, under any name, and in another language drep registers (a
/// C++ file includes a C header, TypeScript imports JavaScript). A tool that
/// reads only its files reads its batch and its config markers, through any
/// symlink, in any directory from a batch file's own up to the root: the workspace is the
/// nearest configured one on disk, and a nearer marker the working tree no
/// longer holds can be the commit's configuration.
fn task_uncommitted_reads(
    task: &PlannedTask,
    base: &Path,
    dirty: &mut Changes<'_>,
    sparse: &mut Changes<'_>,
) -> Vec<PathBuf> {
    // A source-following tool reads every working-tree change. Only a
    // sparse checkout can add a missing marker or batch file to that list.
    let all_dirty = || dirty.paths.iter().map(|path| path.named.clone());
    if task.spec.reads_other_sources && sparse.paths.is_empty() {
        return all_dirty().collect();
    }
    let directories =
        marker_directories(task.files.iter().map(|file| file.absolute.as_path()), base);
    let files: HashSet<PathBuf> = task
        .files
        .iter()
        .map(|file| runner::lexically_normal(&file.absolute))
        .collect();
    let mut reads = sparse.markers(task.spec, &directories);
    reads.extend(named_where(sparse.paths, |path| {
        files.contains(&path.absolute)
    }));
    if task.spec.reads_other_sources {
        reads.extend(all_dirty());
    } else if !dirty.paths.is_empty() {
        reads.extend(dirty.markers(task.spec, &directories));
        let targets = canonical_reads(task, &directories);
        reads.extend(named_where(dirty.paths, |path| {
            files.contains(&path.absolute)
                || path
                    .canonical()
                    .is_some_and(|target| targets.contains(target))
        }));
    }
    reads.sort();
    reads.dedup();
    reads
}

/// What a tool that reads only its files opens, followed through any symlink:
/// its batch files and the config marker it finds in each of `directories`.
/// Git names a symlink's target when the target differs, not the link a batch
/// holds, so a differing path is matched by its canonical target too, as the
/// findings a tool reports through a symlinked checkout are.
fn canonical_reads(task: &PlannedTask, directories: &BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
    let markers = directories.iter().filter_map(|directory| {
        runner::configured_marker(task.spec, directory).map(|name| directory.join(name))
    });
    task.files
        .iter()
        .map(|file| file.absolute.clone())
        .chain(markers)
        .filter_map(|path| path.canonicalize().ok())
        .collect()
}

/// Every directory a tool's config markers for `files` can be rooted in: each
/// file's own directory and every one above it within `base`.
fn marker_directories<'a>(files: impl Iterator<Item = &'a Path>, base: &Path) -> BTreeSet<PathBuf> {
    files
        .filter_map(Path::parent)
        .flat_map(|directory| runner::ancestors_within(directory, base))
        .collect()
}

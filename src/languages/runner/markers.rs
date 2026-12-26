//! Whether a project has opted into a tool, by the configuration files its spec names.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::ancestry::{absolute, ancestors_within};
use crate::languages::matches_extension;
use crate::languages::spec::ToolSpec;

/// Whether the project has opted into this tool.
///
/// "Style adherence where defined": a repo with no eslint config has not
/// chosen eslint's defaults, so running it would invent findings the
/// project never asked for.
pub fn is_configured(spec: &ToolSpec, root: &Path) -> bool {
    configured_marker(spec, root).is_some()
}

/// Which of `config_files` is present in `root`, in declaration order.
///
/// One definition of "which config file is here", because two callers need
/// the answer and they need slightly different halves of it: eligibility
/// wants only whether there was one, while `config_flag` has to pass the
/// *name* to a tool that will not look for its own.
///
/// The list reads as a preference rather than as whatever the filesystem
/// returns, so the first declared match wins. When a spec declares multiple
/// `*.ext` globs (such as `*.sln` and `*.csproj`), `root` is read at most once.
pub(crate) fn configured_marker(spec: &ToolSpec, root: &Path) -> Option<String> {
    let mut entries: Option<Vec<OsString>> = None;
    for name in spec.config_files {
        let Some(extension) = name.strip_prefix("*.") else {
            if root.join(name).exists() {
                return Some((*name).to_owned());
            }
            continue;
        };
        let files = entries.get_or_insert_with(|| {
            let Ok(read_dir) = std::fs::read_dir(root) else {
                // An unreadable directory holds no marker we can see. `exists()`
                // answers false the same way for a path we cannot stat.
                return Vec::new();
            };
            read_dir.flatten().map(|entry| entry.file_name()).collect()
        });
        if let Some(found) = files.iter().find(|found| {
            // A *file* with the extension: a directory named `Widget.csproj` is
            // not a project, and counting it would run the tool one level above
            // the project it was meant to find. Stat only after the extension
            // matches so symlinks follow normally without stating every entry.
            // The extension is classified with its name padding removed, for
            // the reason `without_name_padding` states: a project file named
            // `Widget.csproj ` is still the project the commit records, and an
            // exact comparison would leave the tool unconfigured and the
            // deterministic layer silently skipped.
            matches_extension(Path::new(found), extension) && root.join(found).is_file()
        }) {
            return Some(found.to_string_lossy().into_owned());
        }
    }
    None
}

/// Whether `path` is what the marker `name` names in `workspace`: a `*.ext` marker any file directly in `workspace` with that extension, whatever its case, and any other marker the one path it spells there.
pub(crate) fn marker_names_path(workspace: &Path, name: &str, path: &Path) -> bool {
    match name.strip_prefix("*.") {
        Some(extension) => path.parent() == Some(workspace) && matches_extension(path, extension),
        None => path == workspace.join(name),
    }
}

/// Per-run nearest workspace, including misses, by marker list and directory.
pub(crate) struct ConfigCache {
    repository_root: PathBuf,
    roots: HashMap<&'static [&'static str], HashMap<PathBuf, Option<PathBuf>>>,
}

impl ConfigCache {
    pub(crate) fn new(repository_root: &Path) -> Self {
        Self {
            repository_root: absolute(repository_root),
            roots: HashMap::new(),
        }
    }

    pub(crate) fn configuration_root(&mut self, spec: &ToolSpec, file: &Path) -> Option<PathBuf> {
        let file = if file.is_absolute() {
            file
        } else {
            &self.repository_root.join(file)
        };
        let parent = file.parent()?;
        let roots = self.roots.entry(spec.config_files).or_default();
        if let Some(cached) = roots.get(parent) {
            return cached.clone();
        }

        // Only directories up to the first match share the answer. A sibling
        // checks its own markers before inheriting the common parent's result.
        let mut visited = Vec::new();
        let mut found = None;
        for directory in ancestors_within(parent, &self.repository_root) {
            if let Some(cached) = roots.get(&directory) {
                found = cached.clone();
                break;
            }
            if is_configured(spec, &directory) {
                found = Some(directory.clone());
            }
            visited.push(directory);
            if found.is_some() {
                break;
            }
        }
        for directory in visited {
            roots.insert(directory, found.clone());
        }
        found
    }
}

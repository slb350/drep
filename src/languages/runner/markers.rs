//! Whether a project has opted into a tool, by the configuration files its spec names.

use std::collections::HashMap;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use super::ancestry::{absolute, ancestors_within};
use crate::languages::definitions::BLOOD_LINT;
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
    first_marker(spec.config_files, root)
}

fn first_marker(markers: &[&str], root: &Path) -> Option<String> {
    let mut entries: Option<Vec<OsString>> = None;
    for name in markers {
        let Some(extension) = marker_glob_extension(name) else {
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

/// The only marker pattern is a filename extension. Other names are literal.
pub(crate) fn marker_glob_extension(name: &str) -> Option<&str> {
    name.strip_prefix("*.")
}

/// Per-run nearest workspace, including misses, by marker list and directory.
pub(crate) struct ConfigCache {
    repository_root: PathBuf,
    blood_members: HashMap<PathBuf, Vec<String>>,
    roots: HashMap<&'static [&'static str], HashMap<PathBuf, Option<PathBuf>>>,
}

impl ConfigCache {
    pub(crate) fn new(repository_root: &Path) -> Self {
        Self {
            repository_root: absolute(repository_root),
            blood_members: HashMap::new(),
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
        // Blood resolves member diagnostics from the enclosing workspace,
        // even when launched in the directory containing package.blood.
        if spec.config_files == BLOOD_LINT.config_files {
            return self.blood_root(parent);
        }
        self.nearest(spec.config_files, parent)
    }

    fn blood_root(&mut self, parent: &Path) -> Option<PathBuf> {
        let (workspace_marker, package_marker) = BLOOD_LINT.config_files.split_at(1);
        let workspace = self.nearest(workspace_marker, parent);
        let package = self.nearest(package_marker, parent);
        let (Some(root), Some(folder)) = (&workspace, &package) else {
            return workspace.or(package);
        };
        let Ok(relative) = folder.strip_prefix(root) else {
            return workspace;
        };
        // Cache membership once per package, after checking both boundaries.
        self.roots
            .entry(BLOOD_LINT.config_files)
            .or_default()
            .entry(folder.clone())
            .or_insert_with(|| {
                let members = self
                    .blood_members
                    .entry(root.clone())
                    .or_insert_with(|| blood_members(&root.join(workspace_marker[0])));
                let selected = if members
                    .iter()
                    .any(|pattern| member_matches(relative, pattern))
                {
                    root
                } else {
                    folder
                };
                Some(selected.clone())
            })
            .clone()
    }

    fn nearest(&mut self, markers: &'static [&'static str], parent: &Path) -> Option<PathBuf> {
        let roots = self.roots.entry(markers).or_default();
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
            if first_marker(markers, &directory).is_some() {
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

/// Blood's workspace member list contains quoted paths separated by commas
/// or whitespace. Ignore comments, other fields and quoted syntax. Blood
/// itself still validates the manifest when run from the selected root.
fn blood_members(manifest: &Path) -> Vec<String> {
    static TOKENS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r#"//[^\n]*|"(?:\\.|[^"\\])*"|\bmembers(?:\s|//[^\n]*)*:(?:\s|//[^\n]*)*\[|\]"#,
        )
        .expect("Blood member tokens")
    });
    if !manifest.is_file() {
        return Vec::new();
    }
    let Ok(source) = std::fs::read_to_string(manifest) else {
        return Vec::new();
    };
    TOKENS
        .find_iter(&source)
        .map(|token| token.as_str())
        .skip_while(|token| !token.starts_with("members"))
        .take_while(|token| *token != "]")
        .filter_map(|token| serde_json::from_str::<String>(token).ok())
        .collect()
}

fn member_matches(relative: &Path, pattern: &str) -> bool {
    let pattern = Path::new(pattern.strip_prefix("./").unwrap_or(pattern));
    match pattern.file_name().and_then(|name| name.to_str()) {
        Some("*") => relative.parent() == pattern.parent(),
        Some("**") => relative.starts_with(pattern.parent().expect("glob has a parent")),
        _ => relative == pattern,
    }
}

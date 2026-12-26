//! Tool resolution and eligibility: resolve_tool, is_configured, tool_status.
//!
//! Wired in via `#[cfg(test)] mod tests;` in the parent module. These files were
//! orphaned once - present on disk but reachable by no `mod` declaration, so
//! cargo never compiled them and appending invalid Rust did not fail the build.
//! If you add a file here, declare it in this directory's `mod.rs`.

use tempfile::TempDir;

use super::support::*;
use crate::languages::runner::*;
use crate::languages::spec::{DiagnosticsStream, OutputFormat, ToolSpec};

// ---- resolve_tool ----

#[test]
fn repo_local_executable_is_preferred_over_path() {
    let dir = TempDir::new().unwrap();
    let bin = dir.path().join("mytool");
    write_executable(&bin, "#!/bin/sh\n");

    let spec = ToolSpec {
        local_paths: &["mytool"],
        command: &["mytool"],
        ..ToolSpec::default()
    };

    assert_eq!(resolve_tool(&spec, dir.path()), Some(bin));
}

/// A non-executable repo-local hit is skipped, and resolution continues to
/// PATH rather than stopping.
///
/// The fallthrough is the half that needs an executable on PATH to observe.
/// Asserting only `None` proved nothing: a `resolve_tool` that returned `None`
/// the moment it saw a non-executable local path would pass identically, and
/// the assertion also depended on the host not happening to have a `mytool`
/// installed.
#[test]
fn non_executable_repo_local_path_falls_through_to_path() {
    let dir = TempDir::new().unwrap();

    // Repo-local hit that exists but is not executable: must be skipped.
    std::fs::write(dir.path().join("mytool"), "not executable").unwrap();

    // The same name, executable, on the PATH we hand in. Resolution must
    // reach it rather than stopping at the non-executable local hit.
    let path_dir = TempDir::new().unwrap();
    let on_path = path_dir.path().join("mytool");
    write_executable(&on_path, "#!/bin/sh\nexit 0\n");

    let spec = ToolSpec {
        local_paths: &["mytool"],
        command: &["mytool"],
        ..ToolSpec::default()
    };

    let path = std::env::join_paths([path_dir.path()]).expect("joins");
    assert_eq!(
        resolve_tool_in(&spec, dir.path(), Some(path.as_os_str())),
        Some(on_path),
        "the non-executable local hit must be skipped and PATH consulted"
    );
}

#[test]
fn resolve_tool_returns_none_when_neither_local_nor_path_has_it() {
    let dir = TempDir::new().unwrap();
    let spec = ToolSpec {
        local_paths: &["definitely-not-installed-x9z"],
        command: &["definitely-not-installed-x9z"],
        ..ToolSpec::default()
    };
    assert_eq!(resolve_tool(&spec, dir.path()), None);
}

// ---- is_configured / tool_status ----

#[test]
fn is_configured_true_when_any_config_file_exists() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("pyproject.toml"), "").unwrap();
    assert!(is_configured(&ruff_like_spec(), dir.path()));
}

#[test]
fn tool_status_skipped_when_not_configured_and_detail_lists_config() {
    let dir = TempDir::new().unwrap();
    let outcome = tool_status(&ruff_like_spec(), dir.path());
    assert_eq!(outcome.status, ToolStatus::Skipped);
    // Detail must name a config file, so the user can act on it.
    assert!(
        outcome.detail.contains("pyproject.toml"),
        "detail was {:?}",
        outcome.detail
    );
}

#[test]
fn tool_status_unavailable_when_configured_but_binary_missing() {
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("pyproject.toml"), "").unwrap();
    let spec = ToolSpec {
        name: "ruff",
        local_paths: &["no/such/ruff"],
        command: &["definitely-not-installed-ruff-abc"],
        config_files: &["pyproject.toml"],
        output_format: OutputFormat::Json,
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..ToolSpec::default()
    };
    let outcome = tool_status(&spec, dir.path());
    assert_eq!(outcome.status, ToolStatus::Unavailable);
}

#[test]
fn missing_nested_tool_detail_names_the_workspace_search_boundary() {
    let dir = TempDir::new().unwrap();
    let workspace = dir.path().join("apps/web");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::write(workspace.join("project.config"), "").unwrap();
    let spec = ToolSpec {
        name: "nested-tool",
        local_paths: &["node_modules/.bin/nested-tool"],
        command: &["definitely-not-installed-nested-tool"],
        config_files: &["project.config"],
        ..ToolSpec::default()
    };

    let outcome = tool_status_at(&spec, dir.path(), &workspace);

    assert_eq!(outcome.status, ToolStatus::Unavailable);
    assert!(
        outcome.detail.contains(&workspace.display().to_string()),
        "the diagnostic must name where its ancestor search started: {}",
        outcome.detail
    );
    assert!(
        outcome.detail.contains(&dir.path().display().to_string()),
        "the diagnostic must name the repository boundary: {}",
        outcome.detail
    );
}

/// A `*.ext` config entry matches any file in the directory with that
/// extension, and nothing outside it.
///
/// C# is why this exists: `dotnet format` must run from the directory holding
/// the `.csproj` or `.sln`, and those are named after the project, so no fixed
/// name can find them.
#[test]
fn a_glob_config_marker_matches_by_extension() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let spec = ToolSpec {
        name: "globbed",
        config_files: &["*.csproj"],
        ..ToolSpec::default()
    };

    assert!(
        !is_configured(&spec, root),
        "an empty directory has no marker"
    );

    std::fs::write(root.join("notes.txt"), "").unwrap();
    assert!(
        !is_configured(&spec, root),
        "another extension is not the marker"
    );

    std::fs::write(root.join("Widget.csproj"), "").unwrap();
    assert!(
        is_configured(&spec, root),
        "any name with the extension counts"
    );
}

/// The glob is anchored to the directory, not applied recursively.
///
/// `configuration_root` already walks ancestors to find the workspace; a
/// recursive marker would make every ancestor of a project its workspace too,
/// and the tool would run from the repository root.
#[test]
fn a_glob_config_marker_does_not_look_in_subdirectories() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("src")).unwrap();
    std::fs::write(root.join("src").join("Widget.csproj"), "").unwrap();

    let spec = ToolSpec {
        name: "globbed",
        config_files: &["*.csproj"],
        ..ToolSpec::default()
    };
    assert!(
        !is_configured(&spec, root),
        "the project lives in src/, so src/ is the workspace and not the root"
    );
    assert!(is_configured(&spec, &root.join("src")));
}

/// A literal name that happens to contain `*` is still literal.
#[test]
fn only_a_leading_star_dot_is_treated_as_a_glob() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let spec = ToolSpec {
        name: "literal",
        config_files: &["eslint.config.js"],
        ..ToolSpec::default()
    };
    std::fs::write(root.join("other.js"), "").unwrap();
    assert!(
        !is_configured(&spec, root),
        "a literal entry must not match by extension"
    );
    std::fs::write(root.join("eslint.config.js"), "").unwrap();
    assert!(is_configured(&spec, root));
}

/// A directory named `Widget.csproj` is not a project marker: MSBuild runs
/// from the directory *holding* the project file, and counting a directory
/// would run `dotnet format` one level too high, where it finds no project.
#[test]
fn a_glob_config_marker_matches_files_not_directories() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    std::fs::create_dir(root.join("Widget.csproj")).unwrap();

    let spec = ToolSpec {
        name: "globbed",
        config_files: &["*.csproj"],
        ..ToolSpec::default()
    };
    assert!(
        !is_configured(&spec, root),
        "a directory carrying the extension is not a project file"
    );
}

/// A project file whose name carries padding is still the marker.
///
/// The name is chosen by the commit under review and arrives exactly as
/// spelled, so `Widget.csproj ` is the project file with a trailing space:
/// an exact comparison left the tool unconfigured, the deterministic layer
/// skipped, and a source file in the same commit passed without the project's
/// own checker ever running. The comparison is the same padding-tolerant one
/// every other name classification uses.
#[test]
fn a_glob_config_marker_matches_a_name_with_padding() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let spec = ToolSpec {
        name: "globbed",
        config_files: &["*.csproj"],
        ..ToolSpec::default()
    };

    std::fs::write(root.join("Widget.csproj "), "").unwrap();
    assert!(
        is_configured(&spec, root),
        "a project file with padding is still the project file"
    );

    assert!(
        marker_names_path(root, "*.csproj", &root.join("Other.csproj\t")),
        "an uncommitted project file with padding is still the marker it names"
    );
}

#[test]
fn a_glob_marker_names_only_matching_extensions_in_its_workspace() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let other = root.join("other");

    assert!(marker_names_path(
        root,
        "*.csproj",
        &root.join("Widget.csproj")
    ));
    assert!(marker_names_path(
        root,
        "*.csproj",
        &root.join("Widget.CSPROJ")
    ));
    assert!(
        !marker_names_path(root, "*.csproj", &root.join("notes.txt")),
        "another file in the workspace is not the project marker"
    );
    assert!(
        !marker_names_path(root, "*.csproj", &other.join("Widget.csproj")),
        "a project file below another directory is not this workspace's marker"
    );
}

/// A file above the directory drep runs in is outside it, however its path spells the climb: from `sub/`, the top level's `../top.js` takes no configuration from `sub/`.
#[test]
fn a_file_above_the_root_takes_no_configuration_from_it() {
    let dir = TempDir::new().unwrap();
    let sub = dir.path().join("sub");
    std::fs::create_dir(&sub).unwrap();
    std::fs::write(sub.join("eslint.config.js"), "").unwrap();
    let spec = ToolSpec {
        name: "literal",
        config_files: &["eslint.config.js"],
        ..ToolSpec::default()
    };
    let mut cache = ConfigCache::new(&sub);
    assert_eq!(
        cache.configuration_root(&spec, std::path::Path::new("../top.js")),
        None
    );
    assert_eq!(
        cache.configuration_root(&spec, std::path::Path::new("lib/../a.js")),
        Some(sub.clone())
    );
}

#[test]
fn config_cache_reuses_lookup_per_tool_and_directory() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let pkg = root.join("pkg");
    let other = root.join("other");
    std::fs::create_dir_all(&pkg).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    let marker = pkg.join("eslint.config.js");
    std::fs::write(&marker, "").unwrap();

    let eslint = ToolSpec {
        name: "eslint",
        config_files: &["eslint.config.js"],
        ..ToolSpec::default()
    };
    let ruff = ToolSpec {
        name: "ruff",
        config_files: &["pyproject.toml"],
        ..ToolSpec::default()
    };

    let mut cache = ConfigCache::new(root);
    let expected = Some(absolute(&pkg));
    assert_eq!(
        cache.configuration_root(&eslint, &pkg.join("a.js")),
        expected
    );

    // Removing the marker on disk proves a second lookup in the same directory
    // serves the memoized answer rather than re-walking ancestors.
    std::fs::remove_file(&marker).unwrap();
    assert_eq!(
        cache.configuration_root(&eslint, &pkg.join("b.js")),
        expected
    );
    // A different tool in the same directory and the same tool in a different
    // directory must not collide with the cached entry.
    assert_eq!(cache.configuration_root(&ruff, &pkg.join("a.py")), None);
    assert_eq!(cache.configuration_root(&eslint, &other.join("c.js")), None);
}

#[cfg(unix)]
#[test]
fn a_glob_config_marker_follows_file_symlinks_and_rejects_dir_symlinks() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let target_file = root.join("real.txt");
    let target_dir = root.join("real_dir");
    std::fs::write(&target_file, "").unwrap();
    std::fs::create_dir(&target_dir).unwrap();
    std::os::unix::fs::symlink(&target_dir, root.join("DirLink.csproj")).unwrap();

    let spec = ToolSpec {
        name: "globbed",
        config_files: &["*.csproj"],
        ..ToolSpec::default()
    };
    assert!(
        !is_configured(&spec, root),
        "a symlink to a directory is not a project file"
    );

    std::os::unix::fs::symlink(&target_file, root.join("App.csproj")).unwrap();
    assert!(
        is_configured(&spec, root),
        "a symlink to a regular file must match the glob marker"
    );
}

#[test]
fn config_cache_reuses_shared_ancestors_but_checks_nearer_markers_first() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let pkg = root.join("pkg");
    for child in ["left", "right", "nested"] {
        std::fs::create_dir_all(pkg.join(child)).unwrap();
    }
    let spec = ToolSpec {
        config_files: &["eslint.config.js"],
        ..ToolSpec::default()
    };
    let mut cache = ConfigCache::new(root);
    let marker = pkg.join("eslint.config.js");
    std::fs::write(&marker, "").unwrap();
    assert_eq!(
        cache.configuration_root(&spec, &pkg.join("left/a.js")),
        Some(pkg.clone())
    );

    // A sibling must share the answer from pkg, but a nearer marker wins.
    std::fs::remove_file(marker).unwrap();
    assert_eq!(
        cache.configuration_root(&spec, &pkg.join("right/b.js")),
        Some(pkg.clone())
    );
    std::fs::write(pkg.join("nested/eslint.config.js"), "").unwrap();
    assert_eq!(
        cache.configuration_root(&spec, &pkg.join("nested/c.js")),
        Some(pkg.join("nested"))
    );
    assert_eq!(cache.configuration_root(&spec, &root.join("top.js")), None);
}

#[test]
fn config_cache_reuses_absent_markers_only_for_one_run_and_marker_list() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    let glob = ToolSpec {
        config_files: &["*.csproj"],
        ..ToolSpec::default()
    };
    let literal = ToolSpec {
        config_files: &["Project.csproj"],
        ..ToolSpec::default()
    };
    let mut cache = ConfigCache::new(root);
    let sibling = root.join("src/right/b.cs");
    assert_eq!(
        cache.configuration_root(&glob, &root.join("src/left/a.cs")),
        None
    );
    std::fs::write(root.join("Project.csproj"), "").unwrap();
    assert_eq!(cache.configuration_root(&glob, &sibling), None);
    assert_eq!(
        cache.configuration_root(&literal, &sibling),
        Some(root.to_path_buf())
    );
    assert_eq!(
        ConfigCache::new(root).configuration_root(&glob, &sibling),
        Some(root.to_path_buf())
    );
}

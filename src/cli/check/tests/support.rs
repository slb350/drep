//! Shared fixtures for the `check` suite.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use assert_cmd::Command;

use crate::Exit;
use crate::analysis::findings::{Finding, Severity};
use crate::analysis::result::FailureReason;
use crate::cli::OutputFormat;
use crate::cli::check::{CheckArgs, CheckOutcome, ProviderUse, render};

/// A Git repository with a local semantic reviewer that reports no issues.
pub(super) async fn review_project() -> (tempfile::TempDir, wiremock::MockServer) {
    use crate::test_support::{git_init, server_returning, write_drep_toml};

    let dir = tempfile::tempdir().unwrap();
    git_init(dir.path());
    let server = server_returning(&[r#"{"issues":[]}"#]).await;
    write_drep_toml(dir.path(), &format!("{}/v1", server.uri()));
    (dir, server)
}

/// Build the common paths-mode check arguments used across orchestration tests.
pub(super) fn check_args(paths: Vec<PathBuf>, fail_on: Option<Severity>) -> CheckArgs {
    CheckArgs {
        paths,
        staged: false,
        diff: None,
        tip: None,
        pre_commit_push: false,
        format: OutputFormat::Text,
        fail_on,
        cache_only: false,
        push_gate: false,
        max_review_rounds: None,
        unlimited_reviews: false,
    }
}

/// Run the drep test binary with an isolated cache and bounded network access.
///
/// The policy override names an absent file in `dir`. An installed machine policy
/// still takes precedence; subprocesses cannot displace it. In-process policy
/// tests instead inject the policy path directly.
pub(super) fn run_drep(dir: &Path, args: &[&str]) -> std::process::Output {
    run_drep_with_site(dir, &dir.join("absent-site.toml"), args)
}

/// [`run_drep`] against a named site policy file.
pub(super) fn run_drep_with_site(
    dir: &Path,
    site_path: &Path,
    args: &[&str],
) -> std::process::Output {
    spawn_drep(dir, site_path, None, args)
}

/// [`run_drep_with_site`] with `first_on_path` ahead of the inherited `PATH`.
///
/// Prepended, not replaced: drep spawns `git` to resolve a repository root, so a
/// `PATH` holding only the fixture directory would fail for a reason that has
/// nothing to do with what the test is about.
pub(super) fn run_drep_with_path_prefix(
    dir: &Path,
    site_path: &Path,
    first_on_path: &Path,
    args: &[&str],
) -> std::process::Output {
    spawn_drep(dir, site_path, Some(first_on_path), args)
}

fn spawn_drep(
    dir: &Path,
    site_path: &Path,
    first_on_path: Option<&Path>,
    args: &[&str],
) -> std::process::Output {
    let mut command = Command::new(drep_binary());
    command
        .args(args)
        .current_dir(dir)
        .env("HOME", dir)
        .env("XDG_CACHE_HOME", dir)
        .env(crate::config::site::PATH_VAR, site_path)
        .env_remove("HTTP_PROXY")
        .env_remove("HTTPS_PROXY")
        .env_remove("ALL_PROXY")
        .env_remove("http_proxy")
        .env_remove("https_proxy")
        .env_remove("all_proxy")
        .timeout(Duration::from_secs(15));
    if let Some(first) = first_on_path {
        let inherited = std::env::var_os("PATH").unwrap_or_default();
        let mut entries = vec![first.to_path_buf()];
        entries.extend(std::env::split_paths(&inherited));
        command.env(
            "PATH",
            std::env::join_paths(entries).expect("a joinable PATH"),
        );
    }
    command.output().expect("drep spawns and finishes")
}

/// The built `drep` binary, which a unit test can only find from its own path.
///
/// Cargo sets `CARGO_BIN_EXE_drep` for integration tests, not unit tests, and
/// `assert_cmd::cargo::cargo_bin` falls back to the test executable's parent
/// directory, minus a trailing `deps`. Cargo 1.100's build-dir layout puts a
/// unit test under `<profile>/build/<package>/<hash>/out/` instead, where that
/// fallback finds nothing. Under both layouts the binary is uplifted to the
/// profile directory, which is the nearest ancestor holding it. The walk stops
/// at the directory Cargo marks with `CACHEDIR.TAG`, so a `drep` above the
/// build tree is never run in its place.
fn drep_binary() -> PathBuf {
    if let Some(path) = std::env::var_os("CARGO_BIN_EXE_drep") {
        return path.into();
    }
    let exe = std::env::current_exe().expect("the test executable has a path");
    let name = format!("drep{}", std::env::consts::EXE_SUFFIX);
    for dir in exe.ancestors().skip(1) {
        let candidate = dir.join(&name);
        if candidate.is_file() {
            return candidate;
        }
        if dir.join("CACHEDIR.TAG").is_file() {
            break;
        }
    }
    panic!(
        "no built drep binary above {}; build every target (`cargo test --all-targets`)",
        exe.display()
    );
}

/// A `CheckOutcome` with everything empty and the gate clean.
pub(super) fn outcome() -> CheckOutcome {
    CheckOutcome {
        tool_findings: Vec::new(),
        llm_findings: Vec::new(),
        failures: BTreeMap::new(),
        provider_uses: Vec::new(),
        retry_push: false,
        review_activity: None,
        exit: Exit::Clean,
    }
}

/// An outcome carrying `failures`, with the exit code they imply.
///
/// The exit is derived rather than passed: a failure means exit 2, and a test
/// that could state otherwise would be pinning a combination `run` cannot
/// produce.
pub(super) fn outcome_failing(failures: Vec<(&str, FailureReason)>) -> CheckOutcome {
    let failures: BTreeMap<PathBuf, FailureReason> = failures
        .into_iter()
        .map(|(path, reason)| (PathBuf::from(path), reason))
        .collect();
    CheckOutcome {
        exit: if failures.is_empty() {
            Exit::Clean
        } else {
            Exit::Unanalyzed
        },
        failures,
        ..outcome()
    }
}

/// An outcome carrying tool findings and the exit they imply.
pub(super) fn outcome_with_tool_findings(tool_findings: Vec<Finding>) -> CheckOutcome {
    CheckOutcome {
        exit: if tool_findings.is_empty() {
            Exit::Clean
        } else {
            Exit::FoundIssues
        },
        tool_findings,
        ..outcome()
    }
}

/// Render `outcome` and return what it wrote.
pub(super) fn rendered(outcome: &CheckOutcome, format: OutputFormat) -> String {
    let mut buf: Vec<u8> = Vec::new();
    render::render_to(&mut buf, outcome, format).expect("render");
    String::from_utf8(buf).expect("utf8")
}

/// Render `outcome` as JSON and parse it.
pub(super) fn rendered_json(outcome: &CheckOutcome) -> serde_json::Value {
    serde_json::from_str(&rendered(outcome, OutputFormat::Json)).expect("valid JSON")
}

/// One entry for the `provider_uses` field.
pub(super) fn provider_use(index: usize, model: &str, location: &str, files: usize) -> ProviderUse {
    ProviderUse {
        index,
        model: model.to_owned(),
        location: location.to_owned(),
        files,
    }
}

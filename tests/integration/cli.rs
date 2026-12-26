//! End-to-end exit-code contract.
//!
//! These numbers are what git hooks and CI branch on, so they are checked by
//! spawning the real binary. The unit test in `lib.rs` pins `Exit::code()`,
//! but the mapping that decides a hook's fate - error to exit 2, success to
//! the returned code - lives in `main.rs` and is only observable from outside
//! the process.

use super::common;

use assert_cmd::Command;
use tempfile::TempDir;

fn drep() -> Command {
    let mut command = Command::cargo_bin("drep").expect("binary builds");
    // Machine-level policy, pointed at a file nothing creates. A developer or a
    // runner carrying a real fleet policy would otherwise see this suite behave
    // differently from CI - and a policy naming `refuse_markers` would make every
    // `check` here fail closed, since none of these fixtures is a repository. The
    // one test that wants a policy sets the variable again, and the later value
    // wins.
    command.env("DREP_SITE_CONFIG", absent_site_policy());
    command
}

/// A path no test writes, in a directory only this user can write.
///
/// Not `std::env::temp_dir()`: on Linux that is world-writable `/tmp`, so a
/// leftover file or another user creating one predictable name would supply a real
/// policy to this whole suite - garbage content exits 2 through
/// `SiteConfigError::Parse`, and `refuse_markers` exits 2 through
/// `MarkerRootUnresolved`, since none of these fixtures is a repository.
/// `CARGO_TARGET_TMPDIR` is cargo's own per-crate scratch directory for
/// integration tests, and lives under `target/`.
///
/// Not the empty string either: `DREP_SITE_CONFIG=` deliberately falls back to the
/// machine path rather than switching enforcement off, so an empty override would
/// isolate nothing. Nor does any override displace a policy actually installed at
/// the machine path - on a machine carrying one, these tests read it, which is the
/// layer working as designed.
fn absent_site_policy() -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_TARGET_TMPDIR")).join("absent-site-policy.toml")
}

/// A directory holding one file, for the `lint-docs` and `check` cases.
fn repo_with(name: &str, content: &str) -> TempDir {
    let dir = TempDir::new().expect("temp dir");
    std::fs::write(dir.path().join(name), content).expect("write");
    dir
}

/// Give `dir` a minimal config, so `check` gets past loading one.
///
/// The endpoint is deliberately dead. Every assertion below is about input
/// resolution, which runs before any request - and a test that needed a live
/// model to prove an argument was rejected would be testing the model.
fn with_config(dir: &TempDir) {
    std::fs::write(
        dir.path().join("drep.toml"),
        "[[llm]]\nmodel = \"m\"\nendpoint = \"http://127.0.0.1:59999/v1\"\n",
    )
    .expect("write config");
}

#[test]
fn version_succeeds() {
    drep().arg("--version").assert().success();
}

#[test]
fn help_succeeds() {
    drep().arg("--help").assert().success();
}

#[test]
fn lint_docs_is_report_only_by_default_and_gates_under_strict() {
    // The three exit codes of `lint-docs`, through the real binary, because
    // the mapping from `Exit` to a process status lives in `main.rs`.
    let dir = repo_with("bad.md", "#Heading\n");
    drep()
        .arg("lint-docs")
        .current_dir(dir.path())
        .assert()
        .code(0);
    drep()
        .args(["lint-docs", "--strict"])
        .current_dir(dir.path())
        .assert()
        .code(1);

    let clean = repo_with("good.md", "# Heading\n\nprose\n");
    drep()
        .args(["lint-docs", "--strict"])
        .current_dir(clean.path())
        .assert()
        .code(0)
        .stdout("No issues found.\n");
}

#[test]
fn a_named_file_no_command_can_analyze_never_exits_clean() {
    // The failure a commit gate must never have: exiting 0 without analyzing.
    // Both directions of the file-class split, through the real binary.
    let dir = repo_with("README.md", "# T\n\nprose\n");
    std::fs::write(dir.path().join("main.rs"), "fn main() {}\n").expect("write");
    with_config(&dir);

    let assert = drep()
        .args(["check", "README.md"])
        .current_dir(dir.path())
        .assert()
        .code(2);
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).expect("utf8");
    assert!(stdout.contains("lint-docs"), "{stdout}");

    let assert = drep()
        .args(["lint-docs", "main.rs"])
        .current_dir(dir.path())
        .assert()
        .code(2);
    let stdout = String::from_utf8(assert.get_output().stdout.clone()).expect("utf8");
    assert!(stdout.contains("drep check"), "{stdout}");
}

#[test]
fn an_unparseable_site_policy_exits_two_through_the_real_binary() {
    // The only test that exercises the environment read in
    // `config::site::default_path` together with `main.rs`'s error-to-exit-2
    // mapping. `assert_cmd` sets the variable on the child alone, which is how
    // this reaches code no in-process test can safely touch: `std::env::set_var`
    // is unsafe in edition 2024 and the test process is multi-threaded.
    let dir = repo_with("lib.py", "x = 1\n");
    with_config(&dir);
    let site = dir.path().join("site.toml");
    std::fs::write(&site, "not toml at all\n").expect("write site policy");

    let assert = drep()
        .args(["check", "lib.py"])
        .current_dir(dir.path())
        .env("DREP_SITE_CONFIG", &site)
        .assert()
        .code(2);
    let stderr = String::from_utf8(assert.get_output().stderr.clone()).expect("utf8");
    assert!(
        stderr.contains(&site.display().to_string()),
        "a policy drep could not load is never a clean or a merely-blocked run, \
         and the message has to name the file; got {stderr}"
    );
}

#[test]
fn usage_error_also_blocks() {
    // clap exits 2 on a usage error, colliding with "could not analyze". Both
    // mean "do not let this commit through", so the collision is safe - this
    // test records that it is deliberate rather than unnoticed.
    drep().arg("no-such-command").assert().code(2);
    drep()
        .args(["check", "--fail-on", "critical"])
        .assert()
        .code(2);
    drep().args(["check", "--staged", "a.rs"]).assert().code(2);
}

#[test]
fn no_command_is_a_usage_error() {
    drep().assert().failure();
}

// A pre-commit hook running drep's staged gate reviews what the commit contains,
// however it was made: `git commit -a`, `git commit <paths>` and a commit from an
// index the committer chose are made from an index git names to the hook in
// `GIT_INDEX_FILE`, not from `.git/index`.

const CLEAN_README: &str = "# Title\n\nClean text.\n";
const BROKEN_README: &str = "# Title\n\nClean text.\n\n#Broken heading\n";

/// A repository whose pre-commit hook is drep's strict staged documentation gate, holding a clean committed README that is now broken in the working tree, and its HEAD.
fn gated_repository() -> (TempDir, String) {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path();
    common::git_init(root);
    common::git_must(root, &["config", "--local", "core.hooksPath", "hooks"]);
    std::fs::create_dir(root.join("hooks")).expect("hooks directory");
    common::write_executable(
        &root.join("hooks").join("pre-commit"),
        &format!(
            "#!/bin/sh\nDREP_SITE_CONFIG='{}' exec '{}' lint-docs --staged --strict\n",
            absent_site_policy().display(),
            env!("CARGO_BIN_EXE_drep")
        ),
    );
    std::fs::write(root.join("README.md"), CLEAN_README).expect("write the README");
    common::git_must(root, &["add", "README.md"]);
    common::git_must(root, &["commit", "--quiet", "--no-verify", "-m", "clean"]);
    let head = common::git_must(root, &["rev-parse", "HEAD"]);
    std::fs::write(root.join("README.md"), BROKEN_README).expect("break the README");
    (dir, head)
}

/// Commit from `from` through the gate with `extra` arguments and environment, and check the gate refused, named the issue and left HEAD where it was.
fn assert_gate_refuses(
    dir: &TempDir,
    from: &std::path::Path,
    head: &str,
    extra: &[&str],
    env: &[(&str, &std::path::Path)],
) {
    let mut commit = common::without_outer_git("git", from);
    commit
        .args(["commit", "--quiet", "-m", "broken"])
        .args(extra);
    for (name, value) in env {
        commit.env(name, value);
    }
    let output = commit.output().expect("git must run");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        !output.status.success(),
        "the gate let the commit through: {said}"
    );
    assert!(
        said.contains("missing_space_after_heading"),
        "the gate named the issue: {said}"
    );
    assert_eq!(
        common::git_must(dir.path(), &["rev-parse", "HEAD"]),
        head,
        "nothing was committed"
    );
}

/// Builds the index `index` names from HEAD, as git sees it from `from`, and stages `path` into it.
fn stage_into_index(from: &std::path::Path, index: &std::path::Path, path: &str) {
    for args in [&["read-tree", "HEAD"][..], &["add", path][..]] {
        let status = common::without_outer_git("git", from)
            .env("GIT_INDEX_FILE", index)
            .args(args)
            .status()
            .expect("git must run");
        assert!(
            status.success(),
            "git {args:?} into {} failed",
            index.display()
        );
    }
}

#[test]
fn the_staged_gate_reviews_a_commit_of_every_tracked_change() {
    let (dir, head) = gated_repository();
    assert_gate_refuses(&dir, dir.path(), &head, &["-a"], &[]);
}

#[test]
fn the_staged_gate_reviews_a_commit_of_named_paths() {
    let (dir, head) = gated_repository();
    assert_gate_refuses(&dir, dir.path(), &head, &["--", "README.md"], &[]);
}

#[test]
fn the_staged_gate_reviews_what_the_commit_records_not_the_working_tree() {
    let (dir, head) = gated_repository();
    common::git_must(dir.path(), &["add", "README.md"]);
    std::fs::write(dir.path().join("README.md"), CLEAN_README).expect("restore the README");
    assert_gate_refuses(&dir, dir.path(), &head, &[], &[]);
}

#[test]
fn the_staged_gate_reviews_a_chosen_index_not_the_working_tree() {
    let (dir, head) = gated_repository();
    let elsewhere = TempDir::new().expect("temp dir");
    let index = elsewhere.path().join("alternate.index");
    stage_into_index(dir.path(), &index, "README.md");
    std::fs::write(dir.path().join("README.md"), CLEAN_README).expect("restore the README");
    assert_gate_refuses(&dir, dir.path(), &head, &[], &[("GIT_INDEX_FILE", &index)]);
}

// git opens a relative GIT_INDEX_FILE from the top level of the working tree, where it also runs the hook, whichever directory the commit was made from; GIT_PREFIX names that directory and plays no part in finding the index.
#[test]
fn the_staged_gate_reviews_a_relative_chosen_index_committed_from_a_subdirectory() {
    let (dir, head) = gated_repository();
    let sub = dir.path().join("sub");
    std::fs::create_dir(&sub).expect("subdirectory");
    stage_into_index(&sub, std::path::Path::new("commit.index"), "../README.md");
    assert!(
        dir.path().join("commit.index").is_file(),
        "git wrote the relative index at the top level"
    );
    std::fs::write(dir.path().join("README.md"), CLEAN_README).expect("restore the README");
    assert_gate_refuses(
        &dir,
        &sub,
        &head,
        &[],
        &[("GIT_INDEX_FILE", std::path::Path::new("commit.index"))],
    );
}

#[test]
fn the_staged_gate_passes_a_clean_commit_whatever_the_working_tree_holds() {
    let (dir, head) = gated_repository();
    let clean_edit = format!("{CLEAN_README}\nMore clean text.\n");
    std::fs::write(dir.path().join("README.md"), &clean_edit).expect("edit the README");
    common::git_must(dir.path(), &["add", "README.md"]);
    std::fs::write(dir.path().join("README.md"), BROKEN_README).expect("break the working tree");
    common::git_must(dir.path(), &["commit", "--quiet", "-m", "clean edit"]);
    assert_ne!(common::git_must(dir.path(), &["rev-parse", "HEAD"]), head);
    assert_eq!(
        common::git_must(dir.path(), &["show", "HEAD:README.md"]),
        clean_edit.trim_end()
    );
}

#[test]
fn run_from_a_subdirectory_the_staged_gate_reviews_the_whole_commit_and_names_files_from_there() {
    for relative in ["false", "true"] {
        let dir = TempDir::new().expect("temp dir");
        let root = dir.path();
        common::git_init(root);
        common::git_must(root, &["config", "--local", "diff.relative", relative]);
        std::fs::create_dir(root.join("sub")).expect("subdirectory");
        std::fs::write(root.join("README.md"), CLEAN_README).expect("write the README");
        std::fs::write(root.join("GUIDE.md"), BROKEN_README).expect("write GUIDE.md");
        std::fs::write(root.join("sub").join("README.md"), BROKEN_README)
            .expect("write sub/README.md");
        common::git_must(root, &["add", "README.md", "GUIDE.md", "sub/README.md"]);

        let output = common::without_outer_git(env!("CARGO_BIN_EXE_drep"), &root.join("sub"))
            .env("DREP_SITE_CONFIG", absent_site_policy())
            .args(["lint-docs", "--staged", "--strict"])
            .output()
            .expect("drep must run");
        let said = String::from_utf8_lossy(&output.stdout);
        assert_eq!(
            output.status.code(),
            Some(1),
            "diff.relative={relative}: {said}"
        );
        for named in ["./README.md:5:2", "./../GUIDE.md:5:2"] {
            assert!(
                said.contains(named),
                "diff.relative={relative}: {named} in {said}"
            );
        }
        assert!(
            !said.contains("./../README.md"),
            "diff.relative={relative}: {said}"
        );
    }
}

#[test]
fn synchronous_cli_commands_run_through_the_binary() {
    let dir = TempDir::new().expect("temp dir");
    let root = dir.path();
    let doc = root.join("BROKEN.md");
    std::fs::write(&doc, BROKEN_README).expect("write broken doc");

    let lint = common::without_outer_git(env!("CARGO_BIN_EXE_drep"), root)
        .args(["lint-docs", "--strict", "BROKEN.md"])
        .output()
        .expect("lint-docs must run");
    assert_eq!(lint.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&lint.stdout).contains("missing_space_after_heading"),
        "stdout: {}",
        String::from_utf8_lossy(&lint.stdout)
    );

    let auth = common::without_outer_git(env!("CARGO_BIN_EXE_drep"), root)
        .env("DREP_AUTH_PATH", root.join("auth.toml"))
        .args(["auth", "list"])
        .output()
        .expect("auth list must run");
    assert_eq!(auth.status.code(), Some(0));

    let ack = common::without_outer_git(env!("CARGO_BIN_EXE_drep"), root)
        .args(["acknowledge", "not-a-fingerprint"])
        .output()
        .expect("acknowledge must run");
    assert_eq!(ack.status.code(), Some(2));
}

#[test]
fn staged_docs_share_one_git_blob_reader() {
    let dir = TempDir::new().unwrap();
    let root = dir.path();
    common::git_init(root);
    for name in ["chapter 1.md", "chapter 2.md", "chapter 3.md"] {
        std::fs::write(root.join(name), BROKEN_README).unwrap();
    }
    common::git_must(root, &["add", "."]);
    let trace = root.join("trace.json");
    let output = common::without_outer_git(env!("CARGO_BIN_EXE_drep"), root)
        .env("GIT_TRACE2_EVENT", &trace)
        .args(["lint-docs", "--staged", "--strict"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    let findings = String::from_utf8(output.stdout).unwrap();
    assert_eq!(
        findings.matches("missing_space_after_heading").count(),
        3,
        "{findings}"
    );
    let readers = std::fs::read_to_string(trace)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str::<serde_json::Value>(line).unwrap())
        .filter(|event| event["event"] == "cmd_name" && event["name"] == "cat-file")
        .count();
    assert_eq!(
        readers, 1,
        "staged documents should share a single Git process"
    );
}

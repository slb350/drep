//! End-to-end contracts for the bounded semantic-review cycle.

use std::path::{Path, PathBuf};

use wiremock::MockServer;

use super::super::review_budget::{Budget, Claim};
use super::support::{check_args as args, run_drep};
use crate::analysis::acknowledgements::Store;
use crate::analysis::findings::{Finding, Severity};
use crate::cli::check;
use crate::diff::hunks::Hunk;
use crate::llm::cache::Cache;
use crate::test_support::{
    git_commit_all as commit_all, git_output, server_returning, write_executable,
};

async fn setup_mock(body: &str) -> (tempfile::TempDir, MockServer) {
    let dir = tempfile::tempdir().expect("tempdir");
    let server = server_returning(&[body]).await;
    crate::test_support::git_init(dir.path());
    crate::test_support::write_drep_toml(dir.path(), &format!("{}/v1", server.uri()));
    (dir, server)
}

fn git_head(dir: &Path) -> String {
    git_output(dir, &["rev-parse", "HEAD"])
}

async fn commit_rounds(root: &Path, base: Option<&str>, rounds: u32) {
    let budget = Budget::for_repo(root, base, 3).await.expect("budget");
    for _ in 0..rounds {
        let Claim::Reserved(claim) = budget.claim().expect("claim") else {
            panic!("round must be available");
        };
        claim.commit().expect("commit round");
    }
}

const WARNING: &str =
    r#"{"issues":[{"line":1,"severity":"medium","category":"bug","message":"check pets"}]}"#;

fn commit_pet(root: &Path, version: u32) -> String {
    std::fs::write(root.join("pet.gd"), format!("var age := {version}\n")).unwrap();
    commit_all(root, "pet change");
    git_head(root)
}

fn push(
    root: &Path,
    base: &str,
    tip: &str,
    mode: &str,
    threshold: &str,
    code: i32,
) -> serde_json::Value {
    let output = run_drep(
        root,
        &[
            "check",
            mode,
            "--fail-on",
            threshold,
            "--diff",
            base,
            "--tip",
            tip,
            "--format",
            "json",
        ],
    );
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).expect("JSON check verdict")
}

#[tokio::test(flavor = "multi_thread")]
async fn push_rounds_follow_the_remote_commit_across_fixes_and_ref_aliases() {
    let (dir, server) = setup_mock(
        r#"{"issues":[{"line":1,"severity":"high","category":"bug","message":"fix pets"}]}"#,
    )
    .await;
    let root = dir.path();
    let base = commit_pet(root, 0);
    let remote = "refs/remotes/origin/main";
    git_output(root, &["update-ref", remote, &base]);
    for round in 1..=3 {
        let tip = commit_pet(root, round);
        let from = if round == 2 { "origin/main" } else { &base };
        let result = push(root, from, &tip, "--push-gate", "error", 1);
        assert_eq!(result["review"]["round"], round);
        push(root, &base, &tip, "--cache-only", "error", 1);
    }
    // An empty range has no verdict and cannot complete a cycle.
    let empty = push(root, &base, &base, "--cache-only", "error", 0);
    assert!(empty["review"].is_null());
    let advanced = git_head(root);
    let tip = commit_pet(root, 4);
    push(root, &base, &tip, "--cache-only", "error", 3);
    let denied = push(root, "origin/main", &tip, "--push-gate", "error", 2);
    assert_eq!(denied["unanalyzed"][0]["kind"], "review_limit");
    assert_eq!(crate::test_support::request_count(&server).await, 3);

    git_output(root, &["update-ref", remote, &advanced]);
    let fresh = push(root, "origin/main", &tip, "--push-gate", "error", 1);
    assert_eq!(fresh["review"]["round"], 1);
    let next = commit_pet(root, 5);
    push(root, &base, &next, "--push-gate", "error", 2);
    assert_eq!(crate::test_support::request_count(&server).await, 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn tattooer_warning_warms_and_reconnects_without_spending_a_round() {
    let (dir, server) = setup_mock(WARNING).await;
    let root = dir.path();
    let base = commit_pet(root, 0);
    let tip = commit_pet(root, 1);
    push(root, &base, &tip, "--cache-only", "error", 3);
    let warm = push(root, &base, &tip, "--push-gate", "error", 3);
    assert_eq!(warm["retry_push"], true);
    assert_eq!(warm["review"]["kind"], "reset");
    assert_eq!(warm["findings"].as_array().unwrap().len(), 1);
    push(root, &base, &tip, "--cache-only", "error", 0);
    assert_eq!(crate::test_support::request_count(&server).await, 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn split_diff_reviews_only_the_changed_chunk_and_charges_only_fresh_blockers() {
    use crate::test_support::{reply_matching, request_count};

    let (dir, server) =
        setup_mock(r#"{"issues":[{"line":2,"severity":"info","message":"second"}]}"#).await;
    reply_matching(&server, "var first_payload := \"", WARNING).await;
    let root = dir.path();
    let base = commit_pet(root, 0);
    let change = |first, version| {
        let data = "x".repeat(150_000);
        let source =
            format!("var first_payload := \"{first}{data}\"\nvar second := \"{version}{data}\"\n");
        std::fs::write(root.join("bundle.gd"), source).unwrap();
        crate::test_support::git_add(root, "bundle.gd");
        git_output(root, &["commit", "-m", "update bundle"]);
        git_head(root)
    };

    let first = change(1, 1);
    let cold = push(root, &base, &first, "--push-gate", "warning", 1);
    assert_eq!(cold["review"]["round"], 1);
    assert_eq!(request_count(&server).await, 2);

    let second = change(1, 2);
    let partial = push(root, &base, &second, "--push-gate", "warning", 1);
    assert!(partial["review"].is_null());
    assert_eq!(request_count(&server).await, 3);
    let cached = push(root, &base, &second, "--cache-only", "warning", 1);
    assert_eq!(request_count(&server).await, 3);
    let third = change(2, 2);
    let reverse = push(root, &base, &third, "--push-gate", "warning", 1);
    assert_eq!(reverse["review"]["round"], 2);
    assert_eq!(request_count(&server).await, 4);
    for verdict in [cold, partial, cached, reverse] {
        assert_eq!(verdict["providers"][0]["files"], 1);
        assert_eq!(verdict["findings"].as_array().unwrap().len(), 2);
        assert_eq!(verdict["findings"][0]["line"], 1);
        assert_eq!(verdict["findings"][1]["line"], 2);
        assert!(verdict["unanalyzed"].as_array().unwrap().is_empty());
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn only_a_complete_passing_cache_hit_clears_the_same_base() {
    let (dir, server) = setup_mock(WARNING).await;
    let root = dir.path();
    let base = commit_pet(root, 1);
    for round in 1..=3 {
        let tip = commit_pet(root, round + 1);
        let blocked = push(root, &base, &tip, "--push-gate", "warning", 1);
        assert_eq!(blocked["review"]["round"], round);
    }
    let tip = git_head(root);
    push(root, &base, &tip, "--cache-only", "warning", 1);
    let retry = push(root, &base, &tip, "--cache-only", "error", 0);
    assert_eq!(retry["review"]["kind"], "reset");
    assert_eq!(crate::test_support::request_count(&server).await, 3);
    let next = commit_pet(root, 5);
    let fresh = push(root, &base, &next, "--push-gate", "warning", 1);
    assert_eq!(fresh["review"]["round"], 1);
}

#[tokio::test]
async fn advisory_staged_findings_refund_the_round() {
    let (dir, server) = setup_mock(WARNING).await;
    let root = dir.path();
    commit_pet(root, 0);
    let cache = Cache::new(root.join("cache"), 30, 8 * 1024 * 1024);
    for (age, threshold) in [(1, None), (2, Some(Severity::Error))] {
        std::fs::write(root.join("pet.gd"), format!("var age := {age}\n")).unwrap();
        crate::test_support::git_add(root, "pet.gd");
        let mut staged = args(Vec::new(), threshold);
        staged.staged = true;
        assert_eq!(
            check::run_with(&staged, root, cache.clone()).await.unwrap(),
            check::Exit::Clean
        );
    }
    assert_eq!(crate::test_support::request_count(&server).await, 2);
    let budget = Budget::for_repo(root, None, 3).await.unwrap();
    let Claim::Reserved(claim) = budget.claim().unwrap() else {
        panic!("expected a refund")
    };
    assert_eq!(claim.round(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn fourth_fresh_staged_review_is_blocked_but_cache_and_overrides_remain_available() {
    let (dir, server) = setup_mock(
        r#"{"issues":[{"line":1,"severity":"high","category":"bug","message":"fix me"}]}"#,
    )
    .await;
    std::fs::write(dir.path().join("lib.py"), "x = 0\n").expect("lib.py");
    commit_all(dir.path(), "base");

    for round in 1..=3 {
        std::fs::write(dir.path().join("lib.py"), format!("x = {round}\n")).expect("lib.py");
        crate::test_support::git_add(dir.path(), "lib.py");
        let output = run_drep(dir.path(), &["check", "--staged", "--fail-on", "error"]);
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(output.status.code(), Some(1), "stdout: {stdout}");
        assert!(
            stdout.contains(&format!("Fresh LLM review round {round} of 3")),
            "stdout: {stdout}"
        );
    }

    std::fs::write(dir.path().join("lib.py"), "x = 4\n").expect("lib.py");
    crate::test_support::git_add(dir.path(), "lib.py");
    let blocked = run_drep(dir.path(), &["check", "--staged", "--fail-on", "error"]);
    let blocked_stdout = String::from_utf8_lossy(&blocked.stdout);
    assert_eq!(blocked.status.code(), Some(2), "stdout: {blocked_stdout}");
    assert!(
        blocked_stdout.contains("fresh LLM review limit reached (3 of 3)"),
        "stdout: {blocked_stdout}"
    );
    assert_eq!(crate::test_support::request_count(&server).await, 3);

    // The cap blocks only a cold fourth review. Restoring already-reviewed
    // content reuses its cached verdict without another provider request.
    std::fs::write(dir.path().join("lib.py"), "x = 3\n").expect("lib.py");
    crate::test_support::git_add(dir.path(), "lib.py");
    let cached = run_drep(dir.path(), &["check", "--staged", "--fail-on", "error"]);
    assert_eq!(cached.status.code(), Some(1));
    assert_eq!(crate::test_support::request_count(&server).await, 3);

    std::fs::write(dir.path().join("lib.py"), "x = 4\n").expect("lib.py");
    crate::test_support::git_add(dir.path(), "lib.py");
    let extended = run_drep(
        dir.path(),
        &[
            "check",
            "--staged",
            "--fail-on",
            "error",
            "--max-review-rounds",
            "4",
        ],
    );
    let extended_stdout = String::from_utf8_lossy(&extended.stdout);
    assert_eq!(extended.status.code(), Some(1), "stdout: {extended_stdout}");
    assert!(
        extended_stdout.contains("Fresh LLM review round 4 of 4"),
        "stdout: {extended_stdout}"
    );
    assert_eq!(crate::test_support::request_count(&server).await, 4);

    std::fs::write(dir.path().join("lib.py"), "x = 5\n").expect("lib.py");
    crate::test_support::git_add(dir.path(), "lib.py");
    let unlimited = run_drep(
        dir.path(),
        &[
            "check",
            "--staged",
            "--fail-on",
            "error",
            "--unlimited-reviews",
        ],
    );
    let unlimited_stdout = String::from_utf8_lossy(&unlimited.stdout);
    assert_eq!(
        unlimited.status.code(),
        Some(1),
        "stdout: {unlimited_stdout}"
    );
    assert!(
        unlimited_stdout.contains("Fresh LLM review ran with no round limit"),
        "stdout: {unlimited_stdout}"
    );
    assert_eq!(crate::test_support::request_count(&server).await, 5);
}

#[tokio::test]
async fn clean_push_gate_warm_resets_the_review_cycle() {
    let (dir, server) = setup_mock(r#"{"issues": []}"#).await;
    std::fs::write(dir.path().join("lib.py"), "x = 0\n").expect("lib.py");
    commit_all(dir.path(), "base");
    let base = git_head(dir.path());
    std::fs::write(dir.path().join("lib.py"), "x = 1\n").expect("lib.py");
    commit_all(dir.path(), "change one");

    commit_rounds(dir.path(), Some(&base), 3).await;

    let cache = Cache::new(dir.path().join("reset-cache"), 30, 8 * 1024 * 1024);
    let mut check_args = args(Vec::new(), None);
    check_args.diff = Some(base.clone());
    check_args.push_gate = true;
    check_args.max_review_rounds = Some(4);
    let first = check::run_with(&check_args, dir.path(), cache.clone())
        .await
        .expect("extended clean warm");
    assert_eq!(first, check::Exit::CacheMiss);

    std::fs::write(dir.path().join("lib.py"), "x = 2\n").expect("lib.py");
    commit_all(dir.path(), "change two");
    check_args.max_review_rounds = None;
    let second = check::run_with(&check_args, dir.path(), cache)
        .await
        .expect("default budget after reset");

    assert_eq!(second, check::Exit::CacheMiss);
    assert_eq!(crate::test_support::request_count(&server).await, 2);
}

#[tokio::test]
async fn a_clean_named_path_check_does_not_reset_an_authoritative_cycle() {
    let (dir, server) = setup_mock(r#"{"issues": []}"#).await;
    std::fs::write(dir.path().join("lib.py"), "x = 0\n").expect("lib.py");
    commit_all(dir.path(), "base");

    commit_rounds(dir.path(), None, 3).await;

    let cache = Cache::new(dir.path().join("named-cache"), 30, 8 * 1024 * 1024);
    let named = check::run_with(
        &args(vec![dir.path().join("lib.py")], None),
        dir.path(),
        cache.clone(),
    )
    .await
    .expect("named check");
    assert_eq!(named, check::Exit::Clean);

    std::fs::write(dir.path().join("lib.py"), "x = 1\n").expect("lib.py");
    crate::test_support::git_add(dir.path(), "lib.py");
    let mut staged = args(Vec::new(), None);
    staged.staged = true;
    let blocked = check::run_with(&staged, dir.path(), cache)
        .await
        .expect("bounded staged check");

    assert_eq!(blocked, check::Exit::Unanalyzed);
    assert_eq!(crate::test_support::request_count(&server).await, 1);
}

#[tokio::test]
async fn a_clean_staged_subset_does_not_reset_the_full_change_cycle() {
    let (dir, server) = setup_mock(r#"{"issues": []}"#).await;
    std::fs::write(dir.path().join("lib.py"), "x = 0\n").expect("lib.py");
    commit_all(dir.path(), "base");

    commit_rounds(dir.path(), None, 3).await;

    // The cached staged result is clean, but staged input can be only a subset
    // of the branch. It must not clear a cycle that the full diff has not yet
    // completed.
    std::fs::write(dir.path().join("lib.py"), "x = 1\n").expect("lib.py");
    crate::test_support::git_add(dir.path(), "lib.py");
    let mut staged = args(Vec::new(), None);
    staged.staged = true;
    staged.max_review_rounds = Some(4);
    let cache = Cache::new(dir.path().join("staged-cache"), 30, 8 * 1024 * 1024);
    let clean = check::run_with(&staged, dir.path(), cache.clone())
        .await
        .expect("extended staged review");
    assert_eq!(clean, check::Exit::Clean);

    std::fs::write(dir.path().join("lib.py"), "x = 2\n").expect("lib.py");
    crate::test_support::git_add(dir.path(), "lib.py");
    staged.max_review_rounds = None;
    let blocked = check::run_with(&staged, dir.path(), cache)
        .await
        .expect("default staged review");
    assert_eq!(blocked, check::Exit::Unanalyzed);
    assert_eq!(crate::test_support::request_count(&server).await, 1);
}

#[tokio::test]
async fn pure_analysis_failure_refunds_the_reserved_round() {
    let (dir, server) = setup_mock("this is not JSON").await;
    std::fs::write(dir.path().join("lib.py"), "x = 0\n").expect("lib.py");
    commit_all(dir.path(), "base");
    std::fs::write(dir.path().join("lib.py"), "x = 1\n").expect("lib.py");
    crate::test_support::git_add(dir.path(), "lib.py");
    let mut staged = args(Vec::new(), Some(Severity::Error));
    staged.staged = true;

    let exit = check::run_with(
        &staged,
        dir.path(),
        Cache::new(dir.path().join("failure-cache"), 30, 8 * 1024 * 1024),
    )
    .await
    .expect("failed analysis still returns a verdict");
    assert_eq!(exit, check::Exit::Unanalyzed);

    assert_eq!(
        crate::test_support::request_count(&server).await,
        crate::llm::client::NO_JSON_ATTEMPTS as usize
    );
    let budget = Budget::for_repo(dir.path(), None, 3).await.expect("budget");
    let Claim::Reserved(claim) = budget.claim().expect("round refunded") else {
        panic!("pure failure must not consume a round");
    };
    assert_eq!(claim.round(), 1);
}

#[tokio::test]
async fn mixed_actionable_finding_and_analysis_failure_consumes_the_round() {
    let (dir, server) = setup_mock(
        r#"{"issues":[{"line":1,"severity":"high","category":"bug","message":"real"},{"line":1,"severity":"unknown","category":"bug","message":"bad record"}]}"#,
    )
    .await;
    std::fs::write(dir.path().join("lib.py"), "x = 0\n").expect("lib.py");
    commit_all(dir.path(), "base");
    std::fs::write(dir.path().join("lib.py"), "x = 1\n").expect("lib.py");
    crate::test_support::git_add(dir.path(), "lib.py");
    let mut staged = args(Vec::new(), Some(Severity::Error));
    staged.staged = true;

    let exit = check::run_with(
        &staged,
        dir.path(),
        Cache::new(dir.path().join("mixed-cache"), 30, 8 * 1024 * 1024),
    )
    .await
    .expect("mixed result returns a verdict");
    assert_eq!(exit, check::Exit::Unanalyzed);

    assert_eq!(crate::test_support::request_count(&server).await, 1);
    let budget = Budget::for_repo(dir.path(), None, 3).await.expect("budget");
    let Claim::Reserved(claim) = budget.claim().expect("next round") else {
        panic!("two rounds should remain");
    };
    assert_eq!(claim.round(), 2);
}

#[tokio::test]
async fn an_acknowledged_live_finding_does_not_consume_a_round() {
    let (dir, server) = setup_mock(
        r#"{"issues":[{"line":1,"severity":"high","category":"bug","message":"known false positive"}]}"#,
    )
    .await;
    std::fs::write(dir.path().join("lib.py"), "x = 0\n").expect("lib.py");
    commit_all(dir.path(), "base");
    std::fs::write(dir.path().join("lib.py"), "x = 1\n").expect("lib.py");
    crate::test_support::git_add(dir.path(), "lib.py");

    let mut candidate = vec![Finding {
        kind: "bug".to_owned(),
        severity: Severity::Error,
        file_path: "lib.py".to_owned(),
        line: 1,
        column: None,
        message: "known false positive".to_owned(),
        suggestion: None,
        asserts_compile_failure: false,
        fingerprint: None,
    }];
    let hunks = vec![vec![Hunk::whole_file(PathBuf::from("lib.py"), "x = 1\n")]];
    crate::analysis::acknowledgements::apply(&mut candidate, &hunks, &Store::default());
    let mut store = Store::default();
    store.insert(
        candidate[0]
            .fingerprint
            .clone()
            .expect("source-sensitive fingerprint"),
    );
    store.save(dir.path()).expect("save acknowledgement");

    let mut staged = args(Vec::new(), Some(Severity::Error));
    staged.staged = true;
    let exit = check::run_with(
        &staged,
        dir.path(),
        Cache::new(dir.path().join("acknowledged-cache"), 30, 8 * 1024 * 1024),
    )
    .await
    .expect("acknowledged review");

    assert_eq!(exit, check::Exit::Clean);
    assert_eq!(crate::test_support::request_count(&server).await, 1);
    let budget = Budget::for_repo(dir.path(), None, 3).await.expect("budget");
    let Claim::Reserved(claim) = budget.claim().expect("round one") else {
        panic!("the acknowledged finding must refund the reservation");
    };
    assert_eq!(claim.round(), 1);
}

#[tokio::test]
async fn a_compiler_disproved_live_finding_does_not_consume_a_round() {
    let (dir, server) = setup_mock(
        r#"{"issues":[{"line":1,"severity":"high","category":"bug","message":"this does not compile","compile_failure":true}]}"#,
    )
    .await;
    std::fs::create_dir(dir.path().join("src")).expect("src directory");
    std::fs::write(
        dir.path().join("Cargo.toml"),
        "[package]\nname = \"fixture\"\nversion = \"0.1.0\"\nedition = \"2024\"\n",
    )
    .expect("Cargo.toml");
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "pub fn value() -> u8 { 0 }\n",
    )
    .expect("lib.rs");
    commit_all(dir.path(), "base");
    std::fs::write(
        dir.path().join("src/lib.rs"),
        "pub fn value() -> u8 { 1 }\n",
    )
    .expect("lib.rs");
    crate::test_support::git_add(dir.path(), "src/lib.rs");

    let mut staged = args(Vec::new(), Some(Severity::Error));
    staged.staged = true;
    let exit = check::run_with(
        &staged,
        dir.path(),
        Cache::new(dir.path().join("compile-cache"), 30, 8 * 1024 * 1024),
    )
    .await
    .expect("compiler-grounded review");

    assert_eq!(exit, check::Exit::Clean);
    assert_eq!(crate::test_support::request_count(&server).await, 1);
    let budget = Budget::for_repo(dir.path(), None, 3).await.expect("budget");
    let Claim::Reserved(claim) = budget.claim().expect("round one") else {
        panic!("the disproved finding must refund the reservation");
    };
    assert_eq!(claim.round(), 1);
}

#[tokio::test]
async fn deterministic_findings_prevent_a_full_diff_from_resetting_the_cycle() {
    let (dir, server) = setup_mock(r#"{"issues": []}"#).await;
    std::fs::write(dir.path().join("pyproject.toml"), "").expect("pyproject.toml");
    std::fs::create_dir_all(dir.path().join("venv/bin")).expect("venv bin");
    write_executable(
        &dir.path().join("venv/bin/ruff"),
        "#!/bin/sh\nprintf '%s' '[{\"code\":\"F401\",\"filename\":\"lib.py\",\"location\":{\"row\":1,\"column\":1},\"message\":\"unused import\"}]'\n",
    );
    std::fs::write(dir.path().join("lib.py"), "x = 0\n").expect("lib.py");
    commit_all(dir.path(), "base");
    let base = git_head(dir.path());
    std::fs::write(dir.path().join("lib.py"), "x = 1\n").expect("lib.py");
    commit_all(dir.path(), "change one");

    commit_rounds(dir.path(), Some(&base), 3).await;

    let cache = Cache::new(dir.path().join("tool-cache"), 30, 8 * 1024 * 1024);
    let mut diff = args(Vec::new(), None);
    diff.diff = Some(base.clone());
    diff.max_review_rounds = Some(4);
    let with_tool_finding = check::run_with(&diff, dir.path(), cache.clone())
        .await
        .expect("extended full diff");
    assert_eq!(with_tool_finding, check::Exit::FoundIssues);

    std::fs::write(dir.path().join("lib.py"), "x = 2\n").expect("lib.py");
    commit_all(dir.path(), "change two");
    diff.max_review_rounds = None;
    let still_bounded = check::run_with(&diff, dir.path(), cache)
        .await
        .expect("default full diff");

    assert_eq!(still_bounded, check::Exit::Unanalyzed);
    assert_eq!(crate::test_support::request_count(&server).await, 1);
}

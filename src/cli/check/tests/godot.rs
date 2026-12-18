//! End-to-end Godot discovery, review prompts and Git selection.

use std::fs;
use std::path::Path;

use super::support::run_drep;
use crate::test_support::{
    git_add, git_commit_all, git_init, git_output, request_count, server_returning, write_drep_toml,
};

async fn project() -> (tempfile::TempDir, wiremock::MockServer) {
    let dir = tempfile::tempdir().unwrap();
    git_init(dir.path());
    let server = server_returning(&[r#"{"issues":[]}"#]).await;
    write_drep_toml(dir.path(), &format!("{}/v1", server.uri()));
    (dir, server)
}

fn check(root: &Path, args: &[&str], code: i32) {
    let output = run_drep(root, args);
    assert_eq!(output.status.code(), Some(code), "{args:?}: {output:?}");
}

#[tokio::test(flavor = "multi_thread")]
async fn godot_named_file_and_mixed_scan_use_distinct_prompts() {
    let (dir, server) = project().await;
    let root = dir.path();
    fs::create_dir(root.join(".godot")).unwrap();
    for (name, text) in [
        ("project.godot", "config_version=5"),
        ("hero.gd", "extends CharacterBody2D"),
        ("sky.gdshader", "shader_type sky;"),
        ("glow.gdshaderinc", "const float glow = 0.5;"),
        ("tools.py", "x = 1"),
        ("hero.gd.uid", "uid://hero"),
        (".godot/cached.gd", "generated"),
        ("map.tscn", "[gd_scene]"),
        ("hero.tres", "[gd_resource]"),
    ] {
        fs::write(root.join(name), text).unwrap();
    }
    let output = run_drep(root, &["doctor"]);
    let doctor = String::from_utf8(output.stdout).unwrap();
    for expected in [
        "GDScript: 1 file",
        "Godot Shader: 2 file",
        "Python: 1 file",
        "gdlint: not configured",
    ] {
        assert!(doctor.contains(expected), "{doctor}");
    }
    check(root, &["check", "./hero.gd"], 0);
    assert_eq!(request_count(&server).await, 1);
    check(root, &["check", "."], 0);
    let calls = server.received_requests().await.unwrap();
    assert_eq!(
        calls.len(),
        4,
        "the named file should hit the cache during the scan"
    );
    let script = std::str::from_utf8(&calls[0].body).unwrap();
    for term in [
        "GDScript",
        "Godot 4",
        "queue_free",
        "signal",
        "owner",
        "call_deferred",
        "Resource",
        "Variant",
        "_process",
        "_physics_process",
        "await",
        "extends CharacterBody2D",
        "Review the entire file",
    ] {
        assert!(script.contains(term), "{term} missing from {script}");
    }
    for token in ["shader_type sky", "float glow"] {
        let prompt = calls
            .iter()
            .map(|r| std::str::from_utf8(&r.body).unwrap())
            .find(|body| body.contains(token))
            .unwrap();
        for term in [
            "Godot Shader",
            "Godot 4",
            "uniform",
            "gdshaderinc",
            "fragment",
        ] {
            assert!(prompt.contains(term), "{prompt}");
        }
        assert!(!prompt.contains("queue_free"));
    }
    assert!(
        calls
            .iter()
            .any(|r| String::from_utf8_lossy(&r.body).contains("expert Python"))
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn godot_staged_and_head_diffs_review_only_the_selected_hunks() {
    let (dir, server) = project().await;
    let root = dir.path();
    let path = root.join("hero.gd");
    let source = |n| {
        format!(
            "extends Node\n# outside_hunk\n{}var speed := {n}\n",
            "\n".repeat(crate::diff::CONTEXT_LINES as usize)
        )
    };
    fs::write(&path, source(1)).unwrap();
    git_commit_all(root, "base");
    fs::write(&path, source(2)).unwrap();
    git_add(root, "hero.gd");
    fs::write(&path, source(3)).unwrap();
    check(root, &["check", "--staged"], 0);
    git_commit_all(root, "new speed");
    check(root, &["check", "--diff", "HEAD~1"], 0);
    let calls = server.received_requests().await.unwrap();
    assert_eq!(calls.len(), 2);
    for (call, expected) in calls.iter().zip([2, 3]) {
        let body = std::str::from_utf8(&call.body).unwrap();
        assert!(body.contains("Review the lines marked"));
        assert!(body.contains(&format!("speed := {expected}")));
        assert!(!body.contains("outside_hunk"));
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn godot_push_gate_warms_only_the_explicit_non_head_tip() {
    let (dir, server) = project().await;
    let root = dir.path();
    git_commit_all(root, "base");
    git_output(root, &["checkout", "-b", "feature"]);
    fs::write(root.join("only_on_tip.gd"), "extends Area2D\n").unwrap();
    git_commit_all(root, "feature");
    git_output(root, &["checkout", "main"]);
    let run = |mode, code| {
        check(
            root,
            &["check", "--diff", "main", "--tip", "feature", mode],
            code,
        )
    };
    run("--cache-only", 3);
    assert_eq!(request_count(&server).await, 0);
    run("--push-gate", 3);
    run("--push-gate", 0);
    run("--cache-only", 0);
    let calls = server.received_requests().await.unwrap();
    assert_eq!(calls.len(), 1);
    let body = std::str::from_utf8(&calls[0].body).unwrap();
    assert!(body.contains("extends Area2D") && body.contains("GDScript"));
}

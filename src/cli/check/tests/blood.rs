use std::fs;

use super::support::{review_project, run_drep};
use crate::test_support::{git_add, git_commit_all};

#[tokio::test(flavor = "multi_thread")]
async fn blood_script_review_uses_the_staged_source_without_requiring_a_project() {
    let (dir, server) = review_project().await;
    let root = dir.path();
    git_commit_all(root, "base");
    let path = root.join("script.blood");
    fs::write(&path, "namespace staged_demo\n").unwrap();
    git_add(root, "script.blood");
    fs::write(path, "namespace unstaged_demo\n").unwrap();
    let doctor = String::from_utf8(run_drep(root, &["doctor"]).stdout).unwrap();
    for expected in [
        "Blood: 1 file",
        "blood lint: not configured",
        "bandage: not configured",
    ] {
        assert!(doctor.contains(expected), "{doctor}");
    }
    let result = run_drep(root, &["check", "--staged"]);
    assert!(result.status.success(), "{result:?}");
    let calls = server.received_requests().await.unwrap();
    assert_eq!(calls.len(), 1);
    let body = String::from_utf8_lossy(&calls[0].body);
    for term in ["Blood", "move", "view", "needs", "fails", "staged_demo"] {
        assert!(body.contains(term), "{body}");
    }
    assert!(!body.contains("unstaged_demo"));

    git_commit_all(root, "new script");
    let diff = run_drep(root, &["check", "--diff", "HEAD~1"]);
    assert!(diff.status.success(), "{diff:?}");
    let calls = server.received_requests().await.unwrap();
    assert_eq!(calls.len(), 2);
    assert!(String::from_utf8_lossy(&calls[1].body).contains("namespace unstaged_demo"));
}

#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn blood_batches_member_packages_at_the_workspace_and_narrows_lint() {
    use super::support::run_drep_with_path_prefix;
    use crate::test_support::write_executable;

    let (dir, _server) = review_project().await;
    let root = dir.path();
    for member in ["one", "two"] {
        fs::create_dir(root.join(member)).unwrap();
        fs::write(root.join(member).join("package.blood"), "Package {}").unwrap();
        fs::write(root.join(member).join("main.blood"), "namespace app").unwrap();
    }
    fs::write(
        root.join("workspace.blood"),
        r#"Workspace { members: ["one", "two"] }"#,
    )
    .unwrap();
    write_executable(
        &root.join("blood"),
        r#"#!/bin/sh
test -f workspace.blood && test "$*" = 'lint --json --frozen' || exit 2
echo run >> runs
echo '{"schema_version":1,"count":2,"findings":[{"rule":"unused_local","severity":"warning","span":{"file":"one/main.blood","line":3,"col":4},"message":"ignored binding"},{"rule":"unused_local","severity":"warning","span":{"file":"other.blood","line":4,"col":1},"message":"unrelated binding"}]}'
exit 1
"#,
    );
    let result = run_drep_with_path_prefix(
        root,
        &root.join("absent.toml"),
        root,
        &["check", "one/main.blood", "two/main.blood"],
    );
    let text = String::from_utf8(result.stdout).unwrap();
    assert_eq!(result.status.code(), Some(1), "{text} {:?}", result.stderr);
    assert_eq!(fs::read_to_string(root.join("runs")).unwrap(), "run\n");
    assert!(
        text.contains("one/main.blood") && text.contains("ignored binding"),
        "{text}"
    );
    assert!(!text.contains("unrelated binding"));
}

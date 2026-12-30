use crate::analysis::findings::Severity;
use crate::languages::{
    detect,
    runner::{is_configured, parse_output},
    spec::ToolSpec,
};
use std::path::Path;

fn lint() -> &'static ToolSpec {
    let lang = detect(Path::new("src/tests.BLOOD ")).expect("Blood");
    assert_eq!(lang.name, "blood");
    let [lint, bandage] = lang.tools else {
        panic!("expected blood lint and bandage")
    };
    assert_eq!(bandage.name, "bandage");
    lint
}

#[test]
fn blood_manifests_and_bandage_have_independent_triggers() {
    for name in ["workspace.blood", "package.blood"] {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join(name), "").unwrap();
        let lang = detect(Path::new(name)).unwrap();
        assert!(is_configured(lint(), root.path()));
        let tool = lang.tools[1];
        assert!(!is_configured(tool, root.path()));
        std::fs::write(root.path().join("bandage.toml"), "").unwrap();
        assert!(is_configured(tool, root.path()));
        assert_eq!(tool.command, ["bandage", "--format", "sarif"]);
    }
    assert!(detect(Path::new("blood.lock")).is_none());
    assert!(detect(Path::new("blood-lint.json")).is_none());
}

#[test]
fn blood_lint_preserves_span_rule_severity_and_suggestion() {
    for (level, severity) in [
        ("warning", Severity::Warning),
        ("advice", Severity::Info),
        ("error", Severity::Error),
    ] {
        let report = serde_json::json!({
            "schema_version": 1, "count": 1,
            "findings": [{
                "rule": "unused_local", "severity": level,
                "span": {"file": "src/a.blood", "line": 3, "col": 8},
                "message": "never read", "suggestion": "remove it"
            }]
        });
        let issues = parse_output(lint(), &report.to_string(), "other.blood").unwrap();
        let [issue] = issues.as_slice() else {
            panic!("{issues:?}")
        };
        assert_eq!(issue.kind, "unused_local");
        assert_eq!(issue.severity, severity);
        assert_eq!(issue.file_path, "src/a.blood");
        assert_eq!((issue.line, issue.column), (3, Some(8)));
        assert_eq!(issue.message, "never read");
        assert_eq!(issue.suggestion.as_deref(), Some("remove it"));
    }
}

#[test]
fn blood_compiler_rejections_are_not_lint_or_clean_results() {
    let parse = |s: &str| parse_output(lint(), s, "other.blood");
    assert!(
        parse(r#"{"schema_version":1,"count":0,"findings":[]}"#)
            .unwrap()
            .is_empty()
    );
    let errors = parse(r#"{"stage":"check","ok":false,"diagnostics":["[check] rejected type_mismatch: expected u64\n  --> lib: one/main.blood:15:27\n   |"]}"#).unwrap();
    let [issue] = errors.as_slice() else {
        panic!("{errors:?}")
    };
    assert_eq!(issue.kind, "typecheck");
    assert_eq!(issue.severity, Severity::Error);
    assert_eq!(issue.file_path, "lib: one/main.blood");
    assert_eq!((issue.line, issue.column), (15, Some(27)));
    assert_eq!(
        issue.message,
        "[check] rejected type_mismatch: expected u64"
    );
    for bad in [
        "",
        "garbage",
        "{}",
        r#"{"ok":false,"diagnostics":[]}"#,
        r#"{"ok":false,"diagnostics":["no store"]}"#,
        r#"{"schema_version":1,"count":1,"findings":[]}"#,
        r#"{"schema_version":1,"count":1,"findings":[{}]}"#,
    ] {
        assert!(parse(bad).is_err(), "{bad}");
    }
}

#[test]
fn blood_checks_report_shape_and_surfaces_store_refusals() {
    let parse = |s: &str| parse_output(lint(), s, "other.blood");
    // 0.0.23 mirrors lint findings as diagnostics, without a schema version.
    let legacy = r#"{"count":0,"findings":[],"diagnostics":[]}"#;
    assert!(parse(legacy).unwrap().is_empty());
    let refusal = r#"{"ok":false,"error":"no_store","message":"initialize the store"}"#;
    assert!(
        parse(refusal)
            .unwrap_err()
            .0
            .contains("initialize the store")
    );
    for invalid in [
        r#"{"schema_version":2,"count":0,"findings":[]}"#,
        r#"{"ok":false,"count":0,"findings":[]}"#,
        r#"{"ok":true,"diagnostics":["error\n  --> x.blood:1:1"]}"#,
        r#"{"ok":false,"diagnostics":["error\n  --> x.blood:0:1"]}"#,
        r#"{"ok":false,"diagnostics":["error\n  --> :1:1"]}"#,
        r#"{"ok":false,"diagnostics":["error\n  --> x.blood:2:0"]}"#,
        r#"{"ok":false,"diagnostics":["error\n  --> x.blood:2:4","bad"]}"#,
    ] {
        assert!(parse(invalid).is_err(), "{invalid}");
    }
    let valid = serde_json::json!({"count":1,"findings":[{
        "rule":"unused_local","severity":"warning","span":{"file":"x.blood","line":1,"col":1},
        "message":"unused"
    }]});
    assert_eq!(parse(&valid.to_string()).unwrap().len(), 1);
    for (field, value) in [
        ("/rule", serde_json::json!("")),
        ("/severity", serde_json::json!("unknown")),
        ("/message", serde_json::json!("")),
        ("/span/file", serde_json::json!("")),
        ("/span/line", serde_json::json!(0)),
        ("/span/col", serde_json::json!(0)),
    ] {
        let mut report = valid.clone();
        *report["findings"][0].pointer_mut(field).unwrap() = value;
        assert!(parse(&report.to_string()).is_err(), "{report}");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn blood_refuses_a_clean_payload_on_failure_and_keeps_cross_file_errors() {
    use crate::languages::runner::{ToolStatus, run_tool};
    use crate::test_support::write_executable;
    let root = tempfile::tempdir().unwrap();
    std::fs::write(root.path().join("package.blood"), "").unwrap();
    let tool = ToolSpec {
        local_paths: &["blood"],
        ..lint().clone()
    };
    let run = |json: &str| {
        write_executable(
            &root.path().join("blood"),
            format!(
                "#!/bin/sh\ntest \"$BLOOD_TOOLCHAIN_AUTO\" = 0 || exit 9\nprintf '%s\\n' '{json}'\nexit 1\n"
            ),
        )
    };
    run(r#"{"count":0,"findings":[]}"#);
    let files = ["main.blood".to_owned()];
    let outcome = run_tool(&tool, root.path(), &files).await;
    assert_eq!(outcome.status, ToolStatus::Unavailable);
    run(r#"{"ok":false,"diagnostics":["bad call\n  --> caller.blood:1:1"]}"#);
    let outcome = run_tool(&tool, root.path(), &files).await;
    assert_eq!(outcome.status, ToolStatus::Ok, "{outcome:?}");
    assert_eq!(outcome.findings[0].file_path, "caller.blood");
}

#[test]
fn blood_bandage_reads_sarif_locations_and_rule_ids() {
    let tool = detect(Path::new("main.blood")).unwrap().tools[1];
    let report = serde_json::json!({"runs": [{"results": [{
        "ruleId": "unused-function",
        "level": "error",
        "message": {"text":"nothing uses this function"},
        "locations": [{"physicalLocation": {
            "artifactLocation": {"uri":"app/main.blood"},
            "region":{"startLine":15, "endLine":15}
        }}]
    }]}]});
    let issues = parse_output(tool, &report.to_string(), "other.blood").unwrap();
    let [issue] = issues.as_slice() else {
        panic!("{issues:?}")
    };
    assert_eq!(issue.kind, "unused-function");
    assert_eq!(issue.severity, Severity::Error);
    assert_eq!(issue.file_path, "app/main.blood");
    assert_eq!(issue.line, 15);
    assert_eq!(issue.column, None);
}

#[cfg(unix)]
#[tokio::test]
async fn blood_json_consumer_keeps_its_own_configuration_and_environment() {
    use crate::languages::runner::{ConfigCache, ToolStatus, run_tool};
    use crate::test_support::write_executable;
    let dir = tempfile::tempdir().unwrap();
    let nested = dir.path().join("nested");
    std::fs::create_dir(&nested).unwrap();
    let source = nested.join("test.blood");
    let wrapper = ToolSpec {
        name: "other",
        local_paths: &["other"],
        config_files: &["other.toml"],
        ..lint().clone()
    };
    std::fs::write(dir.path().join("workspace.blood"), "").unwrap();
    std::fs::write(nested.join("other.toml"), "").unwrap();
    let mut cache = ConfigCache::new(dir.path());
    assert_eq!(
        cache.configuration_root(&wrapper, &source),
        Some(nested.clone())
    );
    write_executable(
        &nested.join("other"),
        r#"#!/bin/sh
printf '{"count":0,"findings":[]}'
printf '%s' "$BLOOD_TOOLCHAIN_AUTO" > inherited
"#,
    );
    let outcome = run_tool(&wrapper, &nested, &["test.blood".to_owned()]).await;
    assert_eq!(outcome.status, ToolStatus::Ok);
    assert_eq!(
        std::fs::read_to_string(nested.join("inherited")).unwrap(),
        std::env::var("BLOOD_TOOLCHAIN_AUTO").unwrap_or_default()
    );
}

#[test]
fn blood_mixed_rejections_preserve_location_in_the_batch_failure() {
    let report = r#"{"ok":false,"diagnostics":["no store","bad type\n  --> lib/main.blood:3:5"]}"#;
    let error = parse_output(lint(), report, "other.blood").unwrap_err().0;
    for expected in ["no store", "lib/main.blood:3:5", "bad type"] {
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
fn blood_nested_packages_only_share_a_workspace_when_listed() {
    use crate::languages::runner::ConfigCache;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::write(
        root.join("workspace.blood"),
        r#"Workspace {
        grants: [Grant { via: ["unlisted"] }]
        // members: ["standalone"]
        members: ["app", "pkg/*", // "excluded"
            "libs/**" "./other group/tool"]
        default: ["ignored"]
    }"#,
    )
    .unwrap();
    let mut cache = ConfigCache::new(root);
    for (package, member) in [
        ("unlisted", false),
        ("standalone", false),
        ("app", true),
        ("apps", false),
        ("pkg/tool", true),
        ("pkg/team/tool", false),
        ("libs/group/tool", true),
        ("lib/tool", false),
        ("libs2/app", false),
        ("other group/tool", true),
        ("excluded", false),
        ("ignored", false),
    ] {
        let folder = root.join(package);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("package.blood"), "").unwrap();
        let expected = if member { root } else { &folder };
        assert_eq!(
            cache
                .configuration_root(lint(), &folder.join("src/main.blood"))
                .as_deref(),
            Some(expected),
            "{package}"
        );
    }
    assert_eq!(
        cache
            .configuration_root(lint(), &root.join("workspace.blood"))
            .as_deref(),
        Some(root)
    );
}

#[test]
fn blood_a_scalar_is_not_a_workspace_member_list() {
    use crate::languages::runner::ConfigCache;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let folder = root.join("standalone");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("package.blood"), "").unwrap();
    std::fs::write(
        root.join("workspace.blood"),
        r#"Workspace { members: "oops" default: ["standalone"] }"#,
    )
    .unwrap();
    let mut cache = ConfigCache::new(root);
    assert_eq!(
        cache.configuration_root(lint(), &folder.join("main.blood")),
        Some(folder)
    );
}

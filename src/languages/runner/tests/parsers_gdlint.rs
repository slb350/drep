//! gdtoolkit 4.8 text mode writes diagnostics and the failure count to stderr.

use std::fs;
use std::path::Path;

use crate::languages::detect;
use crate::languages::runner::{ToolStatus, parse_output, resolve_tool_in, tool_status};
use crate::languages::spec::ToolSpec;
use crate::test_support::write_executable;

fn gdlint() -> &'static ToolSpec {
    let gd = detect(Path::new("hero.gd")).expect("GDScript");
    assert_eq!(gd.tools.len(), 1);
    let tool = gd.tools[0];
    assert_eq!(tool.name, "gdlint");
    assert!(detect(Path::new("sky.gdshader")).unwrap().tools.is_empty());
    tool
}

#[test]
fn gdlint_requires_explicit_configuration_and_prefers_local_tools() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let spec = gdlint();
    fs::write(root.join("project.godot"), "").unwrap();
    fs::write(root.join("pyproject.toml"), "").unwrap();
    assert_eq!(tool_status(spec, root).status, ToolStatus::Skipped);
    assert_eq!(resolve_tool_in(spec, root, None), None);
    let path = tempfile::tempdir().unwrap();
    let global = path.path().join("gdlint");
    write_executable(&global, "#!/bin/sh\n");
    let search = Some(path.path().as_os_str());
    assert_eq!(resolve_tool_in(spec, root, search), Some(global));
    for venv in [".venv", "venv"] {
        let project = tempfile::tempdir().unwrap();
        let bin = project.path().join(venv).join("bin");
        fs::create_dir_all(&bin).unwrap();
        write_executable(&bin.join("gdlint"), "#!/bin/sh\n");
        assert_eq!(
            resolve_tool_in(spec, project.path(), search),
            Some(bin.join("gdlint"))
        );
        assert_eq!(
            tool_status(spec, project.path()).status,
            ToolStatus::Skipped
        );
    }
    for marker in ["gdlintrc", ".gdlintrc"] {
        let workspace = tempfile::tempdir().unwrap();
        fs::write(workspace.path().join(marker), "{}").unwrap();
        let missing = ToolSpec {
            command: &["absent-gdlint-test-fixture"],
            ..spec.clone()
        };
        assert_eq!(
            tool_status(&missing, workspace.path()).status,
            ToolStatus::Unavailable
        );
    }
}

#[cfg(unix)]
#[tokio::test]
async fn gdlint_reads_stderr_and_keeps_rule_file_and_line() {
    use crate::languages::runner::run_tool;

    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join(".gdlintrc"), "{}").unwrap();
    fs::create_dir_all(root.join(".venv/bin")).unwrap();
    write_executable(
        &root.join(".venv/bin/gdlint"),
        r#"#!/bin/sh
[ "$#" = 1 ] && [ "$1" = "my game/test.gd" ] || exit 2
echo "$1:2: Error: unused function argument 'myArg' (unused-argument)" >&2
echo 'Failure: 1 problem found' >&2
exit 1
"#,
    );
    let result = run_tool(gdlint(), root, &["my game/test.gd".into()]).await;
    assert_eq!(result.status, ToolStatus::Ok, "{result:?}");
    assert_eq!(result.findings.len(), 1);
    let finding = &result.findings[0];
    assert_eq!(finding.file_path, "my game/test.gd");
    assert_eq!(finding.line, 2);
    assert_eq!(finding.column, None);
    assert_eq!(finding.kind, "unused-argument");
    assert_eq!(finding.message, "unused function argument 'myArg'");
}

#[test]
fn gdlint_cannot_silently_drop_a_parse_error_in_a_batch() {
    let parse = |text: &str| parse_output(gdlint(), text, "test.gd");
    assert!(parse("").unwrap().is_empty());
    let lint = "./a.gd:4: Error: too long (101) (max-line-length)\n";
    let findings = parse(&format!(
        "{lint}C:/game/a.gd:5: Error: message (rule)\nFailure: 2 problems found\n"
    ))
    .unwrap();
    assert_eq!(findings.len(), 2);
    assert_eq!(findings[0].file_path, "a.gd");
    assert_eq!(findings[0].message, "too long (101)");
    assert_eq!(findings[1].file_path, "C:/game/a.gd");
    for invalid in [
        "broken.gd:\n\nUnexpected token",
        "Failure: 1 problem found",
        "a.gd:bad: Error: message (rule)",
        "a.gd:1: Error: no rule",
        "Traceback",
        "Failure: 0 problems found",
        "a.gd:99999999999: Error: issue (rule)\nFailure: 1 problem found",
        "a.gd:1: Error: issue (rule)\nFailure: 2 problems found",
        "a.gd:1: Error: no rule\nFailure: 1 problem found",
    ] {
        assert!(parse(invalid).is_err(), "{invalid}");
    }
    assert!(
        parse(&format!(
            "{lint}broken.gd:\n\nUnexpected token\nFailure: 2 problems found"
        ))
        .is_err()
    );
}

//! End-to-end `run_tool` invocation behaviour against real /bin/sh scripts.

use tempfile::TempDir;

use super::support::*;
use crate::languages::runner::*;

#[tokio::test]
async fn run_tool_returns_skipped_when_no_config_file_present() {
    let spec = ToolSpec {
        name: "ruff",
        local_paths: &["nope"],
        command: &["definitely-not-installed-ruff-xyz"],
        config_files: &["pyproject.toml"],
        output_format: OutputFormat::Json,
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..ToolSpec::default()
    };
    let dir = TempDir::new().unwrap();
    let outcome = run_tool(&spec, dir.path(), &[]).await;
    assert_eq!(outcome.status, ToolStatus::Skipped);
}

#[tokio::test]
async fn run_tool_returns_unavailable_when_binary_cannot_be_found() {
    let spec = ToolSpec {
        name: "no-such-tool",
        local_paths: &[],
        command: &["definitely-not-installed-tool-zzz"],
        config_files: &["any"],
        output_format: OutputFormat::Json,
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..ToolSpec::default()
    };
    let dir = TempDir::new().unwrap();
    std::fs::write(dir.path().join("any"), "").unwrap();
    let outcome = run_tool(&spec, dir.path(), &[]).await;
    assert_eq!(outcome.status, ToolStatus::Unavailable);
}

#[tokio::test]
async fn compilation_ground_truth_requires_a_successful_compiler() {
    for (establishes_compilation, expected) in [(true, true), (false, false)] {
        let dir = TempDir::new().unwrap();
        let bin = dir.path().join("checker");
        write_executable(&bin, "#!/bin/sh\nexit 0\n");
        std::fs::write(dir.path().join("project.config"), "").unwrap();
        let spec = ToolSpec {
            name: "checker",
            command: &["checker"],
            local_paths: &["checker"],
            config_files: &["project.config"],
            output_format: OutputFormat::Lines,
            establishes_compilation,
            ..ToolSpec::default()
        };

        let outcome = run_tool(&spec, dir.path(), &["src/lib.rs".to_owned()]).await;

        assert_eq!(outcome.status, ToolStatus::Ok);
        assert_eq!(
            outcome.compilation_succeeded, expected,
            "a successful linter cannot disprove an LLM compile-error claim"
        );
    }
}

#[tokio::test]
async fn run_tool_reads_stderr_when_diagnostics_stream_is_stderr() {
    // Build a tiny shell script in a temp dir; it writes parseable JSON
    // to stderr and nothing to stdout. With `diagnostics_stream = "stderr"`
    // we expect one finding; flipping the stream to stdout drops it
    // (stdout is empty, so it parses as `[]`).
    let dir = TempDir::new().unwrap();
    let bin = dir.path().join("diag");
    write_executable(
        &bin,
        "#!/bin/sh\nprintf '%s' '[{\"code\":\"E1\",\"filename\":\"x\",\"location\":{\"row\":1,\"column\":1},\"message\":\"m\"}]' 1>&2\n",
    );

    let spec = ToolSpec {
        name: "diag",
        command: &["diag"],
        local_paths: &["diag"],
        config_files: &["marker"],
        output_format: OutputFormat::Json,
        diagnostics_stream: DiagnosticsStream::Stderr,
        ..ToolSpec::default()
    };
    std::fs::write(dir.path().join("marker"), "").unwrap();

    let outcome = run_tool(&spec, dir.path(), &[]).await;
    assert_eq!(outcome.status, ToolStatus::Ok);
    assert_eq!(outcome.findings.len(), 1);
    assert_eq!(outcome.findings[0].kind, "E1");

    // Same tool with `diagnostics_stream = "stdout"` produces nothing
    // from stderr - the round-trip proves the stream is being honoured.
    let spec_stdout = ToolSpec {
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..spec
    };
    let outcome = run_tool(&spec_stdout, dir.path(), &[]).await;
    assert_eq!(outcome.status, ToolStatus::Ok);
    assert!(
        outcome.findings.is_empty(),
        "stdout-streamed run should not pick up stderr diagnostics"
    );
}

#[tokio::test]
async fn run_tool_reports_unavailable_for_unparseable_output_not_empty_ok() {
    let dir = TempDir::new().unwrap();
    let bin = dir.path().join("noisy");
    write_executable(&bin, "#!/bin/sh\necho 'this is not json'\n");

    let spec = ToolSpec {
        name: "noisy",
        command: &["noisy"],
        local_paths: &["noisy"],
        config_files: &["marker"],
        output_format: OutputFormat::Json,
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..ToolSpec::default()
    };
    std::fs::write(dir.path().join("marker"), "").unwrap();

    let outcome = run_tool(&spec, dir.path(), &[]).await;
    assert_eq!(outcome.status, ToolStatus::Unavailable);
    assert!(
        outcome.findings.is_empty(),
        "unparseable must not be reported as zero findings"
    );
}

/// A relative `root` still resolves the repo-local tool.
///
/// `resolve_tool` returns `root.join(relative)`, and the child is spawned with
/// `current_dir(root)` - so a relative root made the child resolve the
/// executable a second time, from inside root: `repo/repo/node_modules/...`.
/// It worked only because the CLI passes "." and the tests pass absolute temp
/// dirs.
#[tokio::test]
async fn a_relative_root_still_finds_the_repo_local_tool() {
    let dir = TempDir::new().unwrap();
    let cwd = std::env::current_dir().expect("cwd");
    let relative = pathdiff_relative(&cwd, dir.path());

    let bin = dir.path().join("mytool");
    write_executable(&bin, "#!/bin/sh\nexit 0\n");
    std::fs::write(dir.path().join("pyproject.toml"), "").unwrap();

    let spec = ToolSpec {
        name: "mytool",
        command: &["mytool"],
        local_paths: &["mytool"],
        config_files: &["pyproject.toml"],
        output_format: OutputFormat::Lines,
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..ToolSpec::default()
    };

    let outcome = run_tool(&spec, &relative, &[]).await;
    assert_ne!(
        outcome.status,
        ToolStatus::Unavailable,
        "a relative root must still spawn the repo-local tool, got {outcome:?}"
    );
}

/// A path for `to` expressed relative to `from`, when `to` is absolute and
/// shares no prefix worth trimming: falls back to the absolute path.
fn pathdiff_relative(from: &std::path::Path, to: &std::path::Path) -> std::path::PathBuf {
    to.strip_prefix(from)
        .map(std::path::Path::to_path_buf)
        .unwrap_or_else(|_| to.to_path_buf())
}

/// A tool declaring `arguments: ToolArguments::Project` is invoked with **no** file
/// arguments.
///
/// `cargo clippy` checks a crate and rejects a path argument outright with
/// "unexpected argument", so appending files made every Rust run fail. drep
/// reported that honestly as `Unavailable` rather than as a clean file - which
/// is why it surfaced as exit 2 on every Rust repository instead of as silence
/// - but the effect was that the deterministic half for Rust never ran at all.
/// The stub records its argv so the absence is asserted directly.
#[tokio::test]
async fn a_whole_project_tool_is_invoked_without_file_arguments() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    let log = install_argv_logging_stub(root, "wholeproject");

    // The extra argument is the point: a whole-project tool still gets its
    // own flags, and only the file list is withheld.
    let spec = ToolSpec {
        command: &["wholeproject", "--flag"],
        ..whole_project_lines_spec()
    };

    let outcome = run_tool(&spec, root, &["a.rs".to_owned(), "b.rs".to_owned()]).await;
    assert_eq!(outcome.status, ToolStatus::Ok, "detail: {}", outcome.detail);

    assert_eq!(
        logged_argv(&log),
        vec!["--flag"],
        "the declared flags are passed and the files are not"
    );
}

/// A file whose name begins with `-` or `@` is passed as a path, not as an
/// instruction to the tool.
///
/// A repository can legitimately contain `--fix`, and every checker drep runs
/// would read that as a flag. A leading `@` names an argument file to
/// checkstyle (picocli) and ktlint (Clikt), which both expand it by default:
/// handed `@Evil.java`, checkstyle 14.5.0 read `Evil.java`'s comment
/// `-x Real -x @` as options and exited 0 having checked only that file.
/// The guard is a `./` prefix rather than a `--` separator, because `--` is
/// not universally accepted across the registered tools while `./` is
/// unambiguous to any argument parser. A name that merely contains either
/// character elsewhere reaches the tool unchanged.
#[tokio::test]
async fn a_filename_a_tool_would_read_as_an_instruction_is_passed_as_a_path() {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).expect("mkdir bin");
    let tool = bin.join("argvdump");
    write_executable(
        &tool,
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done > {}/argv.txt\nexit 0\n",
            dir.path().display()
        ),
    );
    std::fs::write(dir.path().join("pyproject.toml"), "").expect("config");

    let spec = ToolSpec {
        name: "argvdump",
        command: &["argvdump"],
        local_paths: &["bin/argvdump"],
        config_files: &["pyproject.toml"],
        output_format: OutputFormat::Lines,
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..ToolSpec::default()
    };

    let files = ["--fix", "@Evil.java", "a@b.py", "a-b.py", "x.py"].map(str::to_owned);
    let _ = run_tool(&spec, dir.path(), &files).await;

    let argv = std::fs::read_to_string(dir.path().join("argv.txt")).unwrap_or_default();
    assert_eq!(
        argv.lines().collect::<Vec<_>>(),
        ["./--fix", "./@Evil.java", "a@b.py", "a-b.py", "x.py"],
        "only a leading `-` or `@` is guarded, by a `./` prefix"
    );
}

/// A file whose name its tool would rewrite is refused, not handed over.
///
/// cppcheck 2.23.0 deletes every `"` from a path argument and turns every `\`
/// into `/`, and RuboCop 1.93.0 expands an argument holding `*` as a `Dir`
/// glob, which `e*[v].rb` does not match. Handed a staged `ev"il.c` beside a
/// benign `evil.c`, or `e*[v].rb` beside `ev.rb`, each checked only the benign
/// file and exited clean, so the deterministic layer reported nothing for the
/// file the commit adds. A name holding another tool's syntax character still
/// reaches this tool unchanged.
#[tokio::test]
async fn a_file_name_its_tool_would_rewrite_is_refused_rather_than_handed_over() {
    use crate::languages::definitions::{CPPCHECK, RUBOCOP};

    let bundled = ToolSpec {
        command: &["bundle", "exec", "rubocop"],
        ..RUBOCOP.clone()
    };
    let wrapped = ToolSpec {
        command: &["project-cppcheck"],
        ..CPPCHECK.clone()
    };
    let unnamed = ToolSpec {
        command: &[""],
        ..RUBOCOP.clone()
    };
    let local_only = ToolSpec {
        command: &[],
        ..RUBOCOP.clone()
    };
    for (registered, file, refused) in [
        (&unnamed, "lib/*.rb", Some('*')),
        (&local_only, "lib/*.rb", Some('*')),
        (&local_only, "lib/file.rb", None),
        (&bundled, "lib/e*[v].rb", Some('*')),
        (&wrapped, "src\\evil.c", Some('\\')),
        (&CPPCHECK, "ev\"il.c", Some('"')),
        (&CPPCHECK, "src\\evil.c", Some('\\')),
        (&CPPCHECK, "e*[v].c", None),
        (&RUBOCOP, "lib/e*[v].rb", Some('*')),
        (&RUBOCOP, "ev\"il\\x.rb", None),
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let log = install_argv_logging_stub(dir.path(), "stub");
        let spec = ToolSpec {
            local_paths: &["stub"],
            config_files: &["marker"],
            ..registered.clone()
        };

        let outcome = run_tool(&spec, dir.path(), &[file.to_owned()]).await;

        let argv = logged_argv(&log);
        if let Some(syntax) = refused {
            assert_eq!(outcome.status, ToolStatus::Unavailable, "{file}");
            assert!(argv.is_empty(), "{file} reached {}: {argv:?}", spec.name);
            assert_eq!(
                outcome.detail,
                format!(
                    "{} cannot be handed {file}: it reads `{syntax}` in a file name as syntax, so it would check a different file. Rename the file to check it",
                    spec.name
                ),
            );
        } else {
            assert_eq!(argv.last().map(String::as_str), Some(file), "{file}");
        }
    }
}

#[tokio::test]
async fn a_local_executable_keeps_its_file_rules_under_a_custom_label() {
    let dir = TempDir::new().unwrap();
    let log = install_argv_logging_stub(dir.path(), "rubocop");
    let tool = ToolSpec {
        name: "project checker",
        command: &[],
        local_paths: &["rubocop"],
        config_files: &["marker"],
        ..ToolSpec::default()
    };

    let result = run_tool(&tool, dir.path(), &["lib/*.rb".to_owned()]).await;

    assert_eq!(result.status, ToolStatus::Unavailable);
    assert!(result.detail.contains("lib/*.rb"));
    assert!(logged_argv(&log).is_empty());
}

// ---- run_tool: config_flag ----

/// Builds an argv-recording stub in a temp repo, runs `spec` against it, and
/// returns what the tool actually received.
fn argv_after_running(spec: &ToolSpec, config_files: &[&str]) -> (TempDir, Vec<String>) {
    let dir = tempfile::tempdir().expect("tempdir");
    let bin = dir.path().join("bin");
    std::fs::create_dir_all(&bin).expect("mkdir bin");
    write_executable(
        &bin.join("argvdump"),
        format!(
            "#!/bin/sh\nfor a in \"$@\"; do echo \"$a\"; done > {}/argv.txt\nexit 0\n",
            dir.path().display()
        ),
    );
    for config in config_files {
        let path = dir.path().join(config);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("mkdir config parent");
        }
        std::fs::write(path, "").expect("config");
    }
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("runtime");
    runtime.block_on(run_tool(spec, dir.path(), &["Sample.java".to_owned()]));
    let argv = std::fs::read_to_string(dir.path().join("argv.txt")).unwrap_or_default();
    let lines = argv.lines().map(str::to_owned).collect();
    (dir, lines)
}

/// checkstyle exits 1 with "Must specify a config XML" when run bare, so the
/// ruleset `config_files` found has to reach it or the tool can never run.
#[test]
fn config_flag_passes_the_discovered_config_before_the_files() {
    let spec = ToolSpec {
        name: "argvdump",
        command: &["argvdump", "-f", "sarif"],
        local_paths: &["bin/argvdump"],
        config_files: &["config/checkstyle/checkstyle.xml"],
        config_flag: Some("-c"),
        output_format: OutputFormat::Sarif,
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..ToolSpec::default()
    };
    let (_dir, argv) = argv_after_running(&spec, &["config/checkstyle/checkstyle.xml"]);
    assert_eq!(
        argv,
        vec![
            "-f",
            "sarif",
            "-c",
            "config/checkstyle/checkstyle.xml",
            "Sample.java"
        ],
        "the config must land between the static command and the files"
    );
}

/// A glob marker paired with `config_flag` passes the file the glob matched,
/// not the glob.
///
/// Eligibility and the flag now ask one function which marker is present, so
/// they cannot disagree. They used to ask separately, and only the flag side
/// was ignorant of the leading `*.` form: such a tool was judged configured
/// by the glob and then run without the config it cannot start without.
/// Nothing shipped paired the two, so the hole was latent - `dotnet format`
/// has the glob markers and checkstyle has the flag.
#[test]
fn config_flag_passes_the_file_a_glob_marker_matched() {
    let spec = ToolSpec {
        name: "argvdump",
        command: &["argvdump"],
        local_paths: &["bin/argvdump"],
        config_files: &["*.xml"],
        config_flag: Some("-c"),
        output_format: OutputFormat::Sarif,
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..ToolSpec::default()
    };
    let (_dir, argv) = argv_after_running(&spec, &["rules.xml"]);
    assert_eq!(
        argv,
        vec!["-c", "rules.xml", "Sample.java"],
        "the glob must resolve to the matched file name before it reaches the tool"
    );
}

/// The first entry in `config_files` that exists wins, matching the order the
/// list is written in rather than whatever the filesystem returns.
#[test]
fn config_flag_uses_the_first_config_file_that_exists() {
    let spec = ToolSpec {
        name: "argvdump",
        command: &["argvdump"],
        local_paths: &["bin/argvdump"],
        config_files: &["checkstyle.xml", "config/checkstyle/checkstyle.xml"],
        config_flag: Some("-c"),
        output_format: OutputFormat::Sarif,
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..ToolSpec::default()
    };
    let (_dir, argv) = argv_after_running(&spec, &["config/checkstyle/checkstyle.xml"]);
    assert_eq!(
        argv,
        vec!["-c", "config/checkstyle/checkstyle.xml", "Sample.java"]
    );
}

/// A tool that finds its own config is untouched, which is every tool that
/// shipped before this one.
#[test]
fn no_config_flag_leaves_the_command_alone() {
    let spec = ToolSpec {
        name: "argvdump",
        command: &["argvdump", "check"],
        local_paths: &["bin/argvdump"],
        config_files: &["pyproject.toml"],
        config_flag: None,
        output_format: OutputFormat::Lines,
        diagnostics_stream: DiagnosticsStream::Stdout,
        ..ToolSpec::default()
    };
    let (_dir, argv) = argv_after_running(&spec, &["pyproject.toml"]);
    assert_eq!(argv, vec!["check", "Sample.java"]);
}

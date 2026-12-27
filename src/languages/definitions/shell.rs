//! Shell: ShellCheck over `.sh` and `.bash`.

use crate::languages::spec::{
    DEFAULT_TOOL_TIMEOUT_SECS, DiagnosticsStream, LanguageSupport, OutputFormat, ToolArguments,
    ToolSpec,
};

/// Shell deterministic checker.
///
/// `.shellcheckrc` is the one config ShellCheck reads, and a repository
/// without it has not opted into ShellCheck's defaults.
pub static SHELLCHECK: ToolSpec = ToolSpec {
    name: "shellcheck",
    command: &["shellcheck", "-f", "json"],
    local_paths: &[],
    config_files: &[".shellcheckrc"],
    config_flag: None,
    output_format: OutputFormat::Shellcheck,
    diagnostics_stream: DiagnosticsStream::Stdout,
    timeout_secs: DEFAULT_TOOL_TIMEOUT_SECS,
    timeout_context: None,
    establishes_compilation: false,
    serial_in_repository: false,
    arguments: ToolArguments::Files,
    reads_other_sources: true,
    name_syntax: &[],
};

/// Shell language entry.
pub static SHELL: LanguageSupport = LanguageSupport {
    name: "shell",
    display_name: "Shell",
    extensions: &[".sh", ".bash"],
    filenames: &[],
    filename_prefixes: &[],
    tools: &[&SHELLCHECK],
    conventions: &[
        "Unquoted expansions that glob or word-split",
        "Commands whose failure is never checked",
        "Pipelines whose failure set -e does not catch",
        "cd without checking, and traps that never fire on the failure path",
    ],
    vendored_dirs: &[],
};

/// The family's entries in registration order. See `ALL_LANGUAGES`.
pub(crate) static FAMILY: &[&LanguageSupport] = &[&SHELL];

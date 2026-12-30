//! Blood lint checks the project before reporting lint findings. Running
//! a separate check would duplicate both the work and compiler errors.

use crate::languages::spec::{
    DEFAULT_TOOL_TIMEOUT_SECS, DiagnosticsStream, LanguageSupport, OutputFormat, ToolArguments,
    ToolSpec,
};

pub static BLOOD_LINT: ToolSpec = ToolSpec {
    name: "blood lint",
    command: &["blood", "lint", "--json", "--frozen"],
    local_paths: &[],
    config_files: &["workspace.blood", "package.blood"],
    config_flag: None,
    output_format: OutputFormat::Blood,
    diagnostics_stream: DiagnosticsStream::Stdout,
    timeout_secs: DEFAULT_TOOL_TIMEOUT_SECS,
    timeout_context: None,
    // A project lint doesn't prove that every .blood file belongs to a member.
    establishes_compilation: false,
    serial_in_repository: false,
    arguments: ToolArguments::Project,
    reads_other_sources: true,
};

pub static BANDAGE: ToolSpec = ToolSpec {
    name: "bandage",
    command: &["bandage", "--format", "sarif"],
    config_files: &["bandage.toml"],
    output_format: OutputFormat::Sarif,
    ..BLOOD_LINT
};

pub static BLOOD: LanguageSupport = LanguageSupport {
    name: "blood",
    display_name: "Blood",
    extensions: &[".blood"],
    filenames: &[],
    filename_prefixes: &[],
    tools: &[&BLOOD_LINT, &BANDAGE],
    conventions: &[
        "Use Blood's dotted namespaces and explicit visibility. Check package.blood and workspace.blood as manifests, including membership and dependency capabilities",
        "Parameters borrow by default. Check exclusive mut access, move ownership, view lifetimes and consumption of linear resources on every exit",
        "Check needs and provide for service availability, and fails, ?, catch and ?? for lost failures or overbroad recovery",
        "Check UTF-8 byte boundaries on string slices and distinguish traps from typed failures",
    ],
    vendored_dirs: &[".blood"],
};

pub(crate) static FAMILY: &[&LanguageSupport] = &[&BLOOD];

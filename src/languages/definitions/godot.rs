//! Godot 4 scripts and shader sources use separate languages.

use std::path::Path;

use crate::languages::spec::{
    DEFAULT_TOOL_TIMEOUT_SECS, DiagnosticsStream, LanguageSupport, OutputFormat, ToolArguments,
    ToolSpec,
};

const ENGINE_CACHE: &str = ".godot";

/// gdtoolkit looks up its own config from the working directory. A Godot
/// project alone does not request its lint rules. Keep the conservative
/// staged guard since the YAML loader can construct Python objects.
pub static GDLINT: ToolSpec = ToolSpec {
    name: "gdlint",
    command: &["gdlint"],
    local_paths: &["venv/bin/gdlint", ".venv/bin/gdlint"],
    config_files: &["gdlintrc", ".gdlintrc"],
    config_flag: None,
    output_format: OutputFormat::Gdlint,
    diagnostics_stream: DiagnosticsStream::Stderr,
    timeout_secs: DEFAULT_TOOL_TIMEOUT_SECS,
    timeout_context: None,
    establishes_compilation: false,
    serial_in_repository: false,
    arguments: ToolArguments::Files,
    reads_other_sources: true,
    name_syntax: &[],
};

pub static GDSCRIPT: LanguageSupport = LanguageSupport {
    name: "gdscript",
    display_name: "GDScript",
    extensions: &[".gd"],
    filenames: &[],
    filename_prefixes: &[],
    tools: &[&GDLINT],
    conventions: &[
        "Use Godot 4.x GDScript semantics. Check node lifetimes across queue_free(), tree exit and re-entry",
        "Check signal connections for duplicate callbacks and stale targets when nodes are reused",
        "Distinguish scene-tree parenting from owner for scene persistence, and check call_deferred ordering during tree changes",
        "Check for unintended mutation of Resource instances shared between scenes or nodes",
        "Check static types, Variant conversions, nullable casts and typed collection assignments",
        "Distinguish frame updates in _process from fixed physics steps in _physics_process and check delta usage",
        "Check coroutine re-entry and invalidated references after await, including signals that may never arrive",
    ],
    vendored_dirs: &[ENGINE_CACHE],
};

pub static GODOT_SHADER: LanguageSupport = LanguageSupport {
    name: "godot_shader",
    display_name: "Godot Shader",
    extensions: &[".gdshader", ".gdshaderinc"],
    filenames: &[],
    filename_prefixes: &[],
    tools: &[],
    conventions: &[
        "Use Godot 4.x shading language rules for the declared shader_type, render modes and stage-specific built-ins",
        "Check coordinate spaces, vertex-to-fragment varyings, precision, normalization and division by zero",
        "Check uniform types and hints, texture sampling, color space, alpha and depth writes",
        "A .gdshaderinc include may be a fragment of a shader. Check macro and symbol conflicts without requiring standalone declarations",
    ],
    vendored_dirs: &[ENGINE_CACHE],
};

pub(crate) static FAMILY: &[&LanguageSupport] = &[&GDSCRIPT, &GODOT_SHADER];

/// Walks prune the engine cache. Named files and Git hunks bypass the
/// walker, so exclude generated Godot sources at classification too.
pub(crate) fn is_generated(language: &LanguageSupport, path: &Path) -> bool {
    (language.name == GDSCRIPT.name || language.name == GODOT_SHADER.name)
        && path
            .iter()
            .any(|part| part.eq_ignore_ascii_case(ENGINE_CACHE))
}

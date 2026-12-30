//! Blood 0.0.25 emits either a lint report or the compiler's rejection.
//! A rejection stops lint for the entire batch, even when the diagnostic
//! points to a caller outside the selected files.

use std::num::NonZeroU32;

use serde::Deserialize;

use super::TYPE_CHECK_KIND;
use crate::analysis::findings::{Finding, Severity};
use crate::languages::runner::ToolOutputError;

#[derive(Deserialize)]
struct Report {
    schema_version: Option<u32>,
    count: usize,
    findings: Vec<Lint>,
}

#[derive(Deserialize)]
struct Lint {
    rule: String,
    severity: String,
    span: Span,
    message: String,
    suggestion: Option<String>,
}

#[derive(Deserialize)]
struct Span {
    file: String,
    line: NonZeroU32,
    col: NonZeroU32,
}

pub(super) fn parse(output: &str) -> Result<Vec<Finding>, ToolOutputError> {
    let payload: serde_json::Value = serde_json::from_str(output).map_err(invalid_report)?;
    if payload.get("ok").is_some() {
        let failure: Rejection = serde_json::from_value(payload).map_err(invalid_report)?;
        if failure.ok || failure.diagnostics.is_empty() {
            return Err(invalid_report(
                failure.message.as_deref().unwrap_or("missing diagnostics"),
            ));
        }
        // A locationless error means lint could not finish. Keep the
        // batch unavailable, with the first actionable location for context.
        return failure
            .diagnostics
            .iter()
            .map(|entry| compiler_error(entry))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|mut error| {
                if let Some(located) = failure
                    .diagnostics
                    .iter()
                    .find_map(|d| compiler_error(d).ok())
                {
                    error.0.push_str(&format!(
                        " (also {}:{}:{}: {})",
                        crate::text::path_label(&located.file_path),
                        located.line,
                        located.column.expect("compiler diagnostics have columns"),
                        crate::text::excerpt(&located.message, 160)
                    ));
                }
                error
            });
    }

    // 0.0.23 has no version field and repeats findings in diagnostics.
    let report: Report = serde_json::from_value(payload).map_err(invalid_report)?;
    if !matches!(report.schema_version, None | Some(1)) || report.count != report.findings.len() {
        return Err(invalid_report("unexpected schema version or finding count"));
    }
    report.findings.into_iter().map(lint_finding).collect()
}

fn invalid_report(reason: impl std::fmt::Display) -> ToolOutputError {
    ToolOutputError(format!(
        "blood lint: {}",
        crate::text::excerpt(&reason.to_string(), 240)
    ))
}

fn lint_finding(lint: Lint) -> Result<Finding, ToolOutputError> {
    if [&lint.rule, &lint.message, &lint.span.file]
        .iter()
        .any(|s| s.trim().is_empty())
    {
        return Err(invalid_report("empty rule, message or file"));
    }
    let severity = match lint.severity.as_str() {
        "error" => Severity::Error,
        "warning" => Severity::Warning,
        "advice" => Severity::Info,
        other => return Err(invalid_report(format!("unknown severity {other}"))),
    };
    Ok(Finding::deterministic(
        lint.rule,
        severity,
        lint.span.file,
        lint.span.line.get(),
        Some(lint.span.col.get()),
        lint.message,
        lint.suggestion,
    ))
}

#[derive(Deserialize)]
struct Rejection {
    ok: bool,
    message: Option<String>,
    #[serde(default)]
    diagnostics: Vec<String>,
}

fn compiler_error(entry: &str) -> Result<Finding, ToolOutputError> {
    let mut lines = entry.lines();
    let message = lines.next().unwrap_or_default();
    let location = lines
        .find_map(|line| line.trim_start().strip_prefix("--> "))
        .ok_or_else(|| invalid_report(entry))?;
    let mut parts = location.rsplitn(3, ':');
    let mut number = || {
        parts
            .next()?
            .parse::<NonZeroU32>()
            .ok()
            .map(NonZeroU32::get)
    };
    let column = number().ok_or_else(|| invalid_report(entry))?;
    let line = number().ok_or_else(|| invalid_report(entry))?;
    let file = parts
        .next()
        .filter(|path| !path.is_empty())
        .ok_or_else(|| invalid_report(entry))?;
    Ok(Finding::deterministic(
        TYPE_CHECK_KIND.to_owned(),
        Severity::Error,
        file.to_owned(),
        line,
        Some(column),
        message.to_owned(),
        None,
    ))
}

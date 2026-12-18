//! gdtoolkit text mode puts both lint findings and parse failures on stderr.
//! Its GitLab JSON omits parse failures, even in a batch with valid findings.

use std::sync::LazyLock;

use regex::Regex;

use crate::analysis::findings::{Finding, Severity};
use crate::languages::runner::ToolOutputError;

static DIAGNOSTIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(.+):([0-9]+): Error: (.+) \(([^()]+)\)$").expect("gdlint regex")
});

/// Clean runs have empty stderr. On failure every problem must be accounted
/// for, otherwise a partial batch would certify files the parser never read.
pub(super) fn parse(output: &str) -> Result<Vec<Finding>, ToolOutputError> {
    let mut lines = output.lines();
    let Some(summary) = lines.next_back() else {
        return Ok(Vec::new());
    };
    let mut findings = Vec::new();
    for line in lines {
        let caps = DIAGNOSTIC.captures(line).ok_or_else(|| {
            ToolOutputError(format!(
                "gdlint: unrecognized diagnostic: {}",
                crate::languages::runner::stream_detail(line)
            ))
        })?;
        let path = &caps[1];
        let number = caps[2]
            .parse()
            .map_err(|_| ToolOutputError("gdlint: invalid line number".into()))?;
        findings.push(Finding::deterministic(
            caps[4].to_owned(),
            Severity::Error,
            path.strip_prefix("./").unwrap_or(path).to_owned(),
            number,
            None,
            caps[3].to_owned(),
            None,
        ));
    }
    let count = findings.len();
    let noun = if count == 1 { "problem" } else { "problems" };
    if count == 0 || summary != format!("Failure: {count} {noun} found") {
        return Err(ToolOutputError(format!(
            "gdlint: incomplete diagnostics: {}",
            crate::languages::runner::stream_detail(output)
        )));
    }
    Ok(findings)
}

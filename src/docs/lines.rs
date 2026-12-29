//! Checks that need one line and nothing else.
//!
//! Only trailing whitespace applies inside a fence.
//! See [`check_prose`] for the distinction.

use crate::analysis::findings::Finding;
use crate::docs::{Check, LONG_LINE_MAX, Line, finding};

/// Run the prose-only per-line checks over a non-code `line`, pushing onto
/// `out`.
///
/// Trailing whitespace runs separately via [`trailing_whitespace`].
///
/// **Which checks respect a code fence**: the ones whose advice would be wrong
/// inside one.
///
/// - Headings, long lines: prose rules. `#!/bin/bash` inside a ```` ```bash ````
///   sample is a shebang, not a malformed heading - the specific false positive
///   the fence mask was built for - and a 200-character line of code is not a
///   paragraph that needs wrapping.
/// - Headings also skip an HTML block, where a `#` line is raw HTML (`#include`
///   in a `<pre>`); tabs and long lines do not, since their advice is still right.
/// - Tabs: "replace tabs with spaces" is *wrong* inside a fence. A ```` ```make ````
///   sample whose recipe lines are indented with tabs stops being a Makefile if
///   you follow the advice. A check which cannot give correct advice about a
///   line should not fire on it.
/// - Trailing whitespace: fires everywhere, because its advice is right
///   everywhere. Whitespace before a newline is junk in prose and junk in a
///   code sample alike, and unlike a tab it carries no meaning in either.
pub fn check_prose(line: &Line<'_>, file_path: &str, out: &mut Vec<Finding>) {
    tab_character(line, file_path, out);
    long_line(line, file_path, out);
    if !line.in_html {
        heading(line, file_path, out);
    }
}

/// Spaces or tabs immediately before the line ending.
///
/// Fires everywhere, including inside code fences and HTML blocks: whitespace
/// before a newline is junk in prose and code samples alike. Checks `line.text`
/// directly so clean lines never count characters and code lines skip
/// `Vec<char>` decoding altogether.
///
/// The column is the first character of the trailing run, so a fix knows where
/// to cut. Only spaces and tabs count: a trailing non-breaking space is a
/// character the author typed on purpose (or a bug of a different kind), and
/// silently deleting it is not this check's call.
pub fn trailing_whitespace(line: &Line<'_>, file_path: &str, out: &mut Vec<Finding>) {
    let trimmed = line.text.trim_end_matches([' ', '\t']);
    if trimmed.len() == line.text.len() {
        return;
    }
    // Spaces and tabs are single-byte ASCII, so byte delta equals character count.
    let trailing = line.text.len() - trimmed.len();
    let kept = trimmed.chars().count();
    out.push(finding(
        Check::TrailingWhitespace,
        file_path,
        line.number,
        kept as u32 + 1,
        format!("{trailing} trailing whitespace character(s)"),
    ));
}

/// A literal tab anywhere in the line. See [`check_prose`] for why fences are exempt.
fn tab_character(line: &Line<'_>, file_path: &str, out: &mut Vec<Finding>) {
    let Some((before, _)) = line.text.split_once('\t') else {
        return;
    };
    out.push(finding(
        Check::TabCharacter,
        file_path,
        line.number,
        before.chars().count() as u32 + 1,
        "tab character".to_owned(),
    ));
}

/// Markdown allows at most six `#`s in an ATX heading.
const MAX_HEADING_LEVEL: usize = 6;

/// The two heading defects: a heading with no text, and one with no space
/// after its marker.
///
/// Mutually exclusive by construction - the first needs everything after the
/// `#`s to be blank and the second needs the very next character not to be -
/// but written as one function because they share the level count, and a level
/// outside 1..=6 disqualifies both. `#######text` is not a heading at all in
/// markdown, so drep has nothing to say about it.
fn heading(line: &Line<'_>, file_path: &str, out: &mut Vec<Finding>) {
    if !line.text.starts_with('#') {
        return;
    }
    let rest = line.text.trim_start_matches('#');
    let level = line.text.len() - rest.len();
    if level > MAX_HEADING_LEVEL {
        return;
    }
    if rest.trim().is_empty() {
        out.push(finding(
            Check::EmptyHeading,
            file_path,
            line.number,
            1,
            format!("level-{level} heading has no text"),
        ));
    } else if !rest.starts_with(char::is_whitespace) {
        out.push(finding(
            Check::MissingSpaceAfterHeading,
            file_path,
            line.number,
            level as u32 + 1,
            format!("no space after the {level} heading marker(s)"),
        ));
    }
}

/// A prose line longer than [`LONG_LINE_MAX`] characters.
///
/// Characters, not bytes: a line of prose does not become too long because it
/// contains an em dash. The column is the first character past the limit.
fn long_line(line: &Line<'_>, file_path: &str, out: &mut Vec<Finding>) {
    let length = line.text.chars().count();
    if length <= LONG_LINE_MAX {
        return;
    }
    out.push(finding(
        Check::LongLine,
        file_path,
        line.number,
        LONG_LINE_MAX as u32 + 1,
        format!("line is {length} characters (limit {LONG_LINE_MAX})"),
    ));
}

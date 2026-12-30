//! The text the LLM sees, plus the line numbers that text legitimately
//! covers.
//!
//! The format exists to solve one problem: **line-number provenance**. If the
//! model is handed a bare diff it must infer file line numbers from the `@@`
//! header, which it does unreliably; every finding then points at the wrong
//! code and looks perfectly plausible. So the payload states each line's real
//! file line number explicitly in the gutter, and the caller keeps the set of
//! numbers that were actually shown. The analyzer drops any finding whose line
//! is not in that set, because such a finding is about code the model was never
//! shown.
//!
//! The numbering itself is not implemented here: it comes from
//! [`Hunk::numbered_lines`], which is the single home of the rule that a
//! removed line does not consume a line number.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::Path;

use crate::diff::hunks::{Hunk, HunkLine};
use crate::languages::spec::LanguageSupport;

/// The largest payload drep will send to the model, in bytes.
///
/// `render_within` counts the exact bytes while retaining only bounded
/// output. [`crate::analysis::code_quality::CodeQualityAnalyzer::analyze_file`]
/// applies this ceiling to every input mode.
///
/// It used to live in `cli::check` and was consulted only in paths mode, so a
/// newly-added 5 MB file reached the model whole through `--staged` or
/// `--diff`, the two modes a commit gate actually runs in. The check belongs
/// on the rendered payload because that is the one thing every input mode
/// produces.
///
/// Oversized diffs can be reviewed in parts. A whole file or a single
/// changed line that cannot fit still fails with
/// [`crate::analysis::result::FailureReason::PayloadTooLarge`].
pub const PAYLOAD_MAX_BYTES: u64 = 256 * 1024;

/// A rendered payload plus the file line numbers it legitimately covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    /// The text handed to the model.
    pub text: String,
    /// Every new-file line number that appears in `text` with a number in the
    /// gutter — `Context` and `Added` lines. The analyzer drops any finding
    /// whose line is not in this set, because such a finding is about code the
    /// model was never shown.
    ///
    /// Context lines are included deliberately: they were shown with their
    /// real numbers, so a finding on one is an observation about code the
    /// model actually read, not a hallucination.
    pub valid_lines: BTreeSet<u32>,
}

/// Outcome of bounded payload rendering.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum RenderOutcome {
    /// Rendered payload within the caller's byte ceiling.
    Ready(String),
    /// The rendered payload would exceed the ceiling; `bytes` is its exact byte
    /// length, counted without retaining the full text in memory.
    TooLarge { bytes: u64 },
}

/// Sink that buffers rendered text while within `max_bytes`, then releases the
/// buffer and counts only the remaining length so an oversized diff cannot
/// spike memory while still reporting its exact rendered byte count.
struct BoundedBuffer {
    text: String,
    bytes: u64,
    max_bytes: u64,
}

impl BoundedBuffer {
    fn new(capacity: usize, max_bytes: u64) -> Self {
        Self {
            text: String::with_capacity(capacity),
            bytes: 0,
            max_bytes,
        }
    }

    fn header(&mut self, path: &Path, language: &LanguageSupport, scope: Scope) {
        let _ = writeln!(self, "File: {}", path.display());
        let _ = writeln!(self, "Language: {}\n", language.display_name);
        match scope {
            Scope::File => self.push_str("Review the entire file."),
            Scope::Removals => self.push_str(
                "Review removals (`-`) only. Cite a nearby numbered line. Here `+` is for reference.",
            ),
            Scope::Diff | Scope::Excerpt => {
                self.push_str(if matches!(scope, Scope::Excerpt) {
                    "Review lines marked `+` in a diff excerpt. Unchanged context is omitted."
                } else {
                    "Review the lines marked `+`. Lines with no marker are unchanged context."
                });
                self.push_str(" Lines marked `-` were removed and have no line number; do not report findings on them.");
            }
        }
        self.push_str(" Report each finding using the line number shown in the gutter.\n\n");
    }

    fn push_str(&mut self, s: &str) {
        self.bytes = self.bytes.saturating_add(s.len() as u64);
        if self.bytes > self.max_bytes {
            self.text = String::new();
            return;
        }
        self.text.push_str(s);
    }

    /// The gutter is at least six columns wide. Removed lines have a
    /// blank gutter. Feeding each part to the same sink keeps the byte
    /// count exact after overflow, including seven- to ten-digit numbers.
    fn push_line(&mut self, number: Option<u32>, line: &HunkLine) {
        let mut buffer = itoa::Buffer::new();
        let digits = match number {
            Some(n) => buffer.format(n),
            None => "",
        };
        self.push(line.marker());
        self.push_str("      ".get(digits.len()..).unwrap_or_default());
        self.push_str(digits);
        self.push_str(" | ");
        self.push_str(line.content());
        self.push_str("\n");
    }

    fn push(&mut self, ch: char) {
        let mut buf = [0u8; 4];
        self.push_str(ch.encode_utf8(&mut buf));
    }
}

impl std::fmt::Write for BoundedBuffer {
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.push_str(s);
        Ok(())
    }
}

/// Render every hunk belonging to one file into a single payload.
///
/// The file path is taken from the hunks themselves rather than passed
/// alongside them — they all carry it, and a separate argument would be a
/// second copy for the caller to keep in sync with no way to check it.
/// `hunks` must therefore all share a `file_path`; they are rendered in
/// ascending `new_start` order. Returns `None` when `hunks` is empty.
///
/// The language arrives as a [`LanguageSupport`], not a string: `languages/`
/// is the only place a language is named, and `display_name` is the name
/// meant for the model. A bare `&str` here would let a caller pass the
/// registry key (`"rust"`) where the prompt wants `"Rust"`, with nothing to
/// catch it.
pub fn render(language: &LanguageSupport, hunks: &[Hunk]) -> Option<Payload> {
    match render_within(language, hunks, u64::MAX)? {
        RenderOutcome::Ready(text) => Some(Payload {
            text,
            valid_lines: valid_lines(hunks),
        }),
        RenderOutcome::TooLarge { .. } => {
            unreachable!("a rendered payload cannot exceed u64::MAX")
        }
    }
}

/// Only responses with findings need a membership check. Use the same
/// numbering as the renderer, including saturating and overlapping hunks.
pub(super) fn valid_lines(hunks: &[Hunk]) -> BTreeSet<u32> {
    hunks
        .iter()
        .flat_map(Hunk::numbered_new_lines)
        .map(|(n, _)| n)
        .collect()
}

/// Render every hunk belonging to one file while bounding retained memory to
/// `max_bytes`. Returns [`RenderOutcome::TooLarge`] with the exact rendered
/// byte count when the output would exceed `max_bytes`.
pub(super) fn render_within(
    language: &LanguageSupport,
    hunks: &[Hunk],
    max_bytes: u64,
) -> Option<RenderOutcome> {
    let (first, rest) = hunks.split_first()?;
    let file_path = &first.file_path;
    // Whole files and single-hunk diffs need no ordering buffer.
    let ordered;
    let sorted = if rest.is_empty() {
        std::slice::from_ref(&first)
    } else {
        ordered = sorted_hunks(hunks);
        ordered.as_slice()
    };

    let estimated = sorted
        .iter()
        .flat_map(|h| &h.lines)
        .map(|l| l.content().len().saturating_add(12))
        .fold(256usize, usize::saturating_add)
        .min(usize::try_from(max_bytes).unwrap_or(usize::MAX));
    let mut text = BoundedBuffer::new(estimated, max_bytes);
    text.header(file_path, language, scope(sorted));

    let mut last_numbered: Option<u32> = None;

    for hunk in sorted {
        if let Some(prev) = last_numbered {
            let gap = hunk.new_start.saturating_sub(prev.saturating_add(1));
            if gap > 0 {
                let _ = writeln!(text, "... {gap} lines omitted ...");
            }
        }

        for (number, line) in hunk.numbered_lines() {
            text.push_line(number, line);
            if number.is_some() {
                last_numbered = number;
            }
        }
    }

    if text.bytes > max_bytes {
        Some(RenderOutcome::TooLarge { bytes: text.bytes })
    } else {
        Some(RenderOutcome::Ready(text.text))
    }
}

type Row<'a> = (Option<u32>, &'a HunkLine);

/// Borrow original rows with their gutters. An excerpt made entirely
/// of removals also includes a surviving line from the same hunk.
pub(super) struct Chunk<'a> {
    lines: Vec<Row<'a>>,
    bytes: u64,
    scope: Scope,
}

impl Chunk<'_> {
    pub(super) fn valid_lines(&self) -> BTreeSet<u32> {
        self.lines.iter().filter_map(|(n, _)| *n).collect()
    }

    pub(super) fn removal_lines(&self) -> Option<impl Iterator<Item = &HunkLine>> {
        matches!(self.scope, Scope::Removals).then(|| self.lines.iter().map(|(_, line)| *line))
    }

    pub(super) fn render(&self, path: &Path, language: &LanguageSupport) -> String {
        let mut text = BoundedBuffer::new(self.bytes as usize, PAYLOAD_MAX_BYTES);
        text.header(path, language, self.scope);
        for &(number, line) in &self.lines {
            text.push_line(number, line);
        }
        assert_eq!(
            text.text.len() as u64,
            self.bytes,
            "validated chunk must fit"
        );
        text.text
    }
}

fn sorted_hunks(hunks: &[Hunk]) -> Vec<&Hunk> {
    let mut ordered = hunks.iter().collect::<Vec<_>>();
    ordered.sort_by_key(|h| h.new_start);
    ordered
}

/// Count through the same renderer used for the request. An indivisible
/// row fails the entire plan before the first part can leave the machine.
fn row_bytes(&(number, line): &Row<'_>) -> u64 {
    let mut row = BoundedBuffer::new(0, 0);
    row.push_line(number, line);
    row.bytes
}

fn pack<'a>(
    rows: impl Iterator<Item = Row<'a>>,
    overhead: u64,
    scope: Scope,
) -> Option<Vec<Chunk<'a>>> {
    let mut chunks = Vec::new();
    let mut lines = Vec::new();
    let mut bytes = overhead;
    for row in rows {
        let size = row_bytes(&row);
        // A removal can still fit with the shorter removal-specific header.
        if overhead + size > PAYLOAD_MAX_BYTES
            && (row.0.is_some() || matches!(scope, Scope::Removals))
        {
            return None;
        }
        if bytes + size > PAYLOAD_MAX_BYTES && !lines.is_empty() {
            chunks.push(Chunk {
                lines,
                bytes,
                scope,
            });
            lines = Vec::new();
            bytes = overhead;
        }
        lines.push(row);
        bytes += size;
    }
    if !lines.is_empty() {
        chunks.push(Chunk {
            lines,
            bytes,
            scope,
        });
    }
    Some(chunks)
}

fn has_number(chunk: &Chunk<'_>) -> bool {
    chunk.lines.iter().any(|(number, _)| number.is_some())
}

/// Ignore unchanged rows unless an excerpt would have no surviving line.
pub(super) fn chunks<'a>(language: &LanguageSupport, hunks: &'a [Hunk]) -> Vec<Chunk<'a>> {
    let mut header = BoundedBuffer::new(0, 0);
    header.header(&hunks[0].file_path, language, Scope::Excerpt);
    let ordered = sorted_hunks(hunks);
    let changes = ordered
        .iter()
        .flat_map(|h| h.numbered_lines())
        .filter(|(_, line)| !matches!(line, HunkLine::Context(_)));
    let Some(parts) = pack(changes, header.bytes, Scope::Excerpt) else {
        return Vec::new();
    };
    if parts.iter().all(has_number) {
        return parts;
    }
    anchor_removals(language, &ordered, parts).unwrap_or_default()
}

/// Use the smallest numbered row in the adjacent stretch of context.
/// A huge immediate neighbor can otherwise cost one request per removal.
fn context<'a>(rows: &mut std::iter::Peekable<impl Iterator<Item = Row<'a>>>) -> Option<Row<'a>> {
    std::iter::from_fn(|| rows.next_if(|(_, l)| matches!(l, HunkLine::Context(_))))
        .min_by_key(row_bytes)
}

/// Count contiguous changes, preserving their context on both sides. Runs
/// end at hunk boundaries even when there is no intervening context.
fn change_runs(hunk: &Hunk) -> impl Iterator<Item = (usize, Option<Row<'_>>, Option<Row<'_>>)> {
    let mut rows = hunk.numbered_lines().peekable();
    let mut before = context(&mut rows);
    std::iter::from_fn(move || {
        rows.peek()?;
        let mut count = 0;
        let added =
            std::iter::from_fn(|| rows.next_if(|(_, l)| !matches!(l, HunkLine::Context(_))))
                .inspect(|_| count += 1)
                .filter(|(n, _)| n.is_some())
                .min_by_key(row_bytes);
        let after = context(&mut rows);
        let previous = std::mem::replace(&mut before, after);
        // A complete replacement may have no unchanged lines. A short
        // addition can serve as a reference, then gets its own normal review.
        let reference = after.into_iter().chain(added).min_by_key(row_bytes);
        Some((count, previous, reference))
    })
}

/// Walk the original runs in step with the packed changes. Only repack
/// removal-only parts, reserving a local surviving line on every piece.
fn anchor_removals<'a>(
    language: &LanguageSupport,
    hunks: &[&'a Hunk],
    parts: Vec<Chunk<'a>>,
) -> Option<Vec<Chunk<'a>>> {
    let mut header = BoundedBuffer::new(0, 0);
    header.header(&hunks[0].file_path, language, Scope::Removals);
    let mut result = Vec::new();
    let mut runs = hunks.iter().flat_map(|hunk| change_runs(hunk)).peekable();
    for part in parts {
        let numbered = has_number(&part);
        let mut rows = part.lines.as_slice();
        while !rows.is_empty() {
            let (remaining, before, after) = runs.peek_mut()?;
            let (segment, rest) = rows.split_at(rows.len().min(*remaining));
            rows = rest;
            if !numbered {
                let (anchor, first) = [(*after, false), (*before, true)]
                    .into_iter()
                    .filter_map(|(row, first)| Some((row?, first)))
                    .min_by_key(|(row, _)| row_bytes(row))?;
                let cost = header.bytes + row_bytes(&anchor);
                for mut piece in pack(segment.iter().copied(), cost, Scope::Removals)? {
                    if first {
                        piece.lines.insert(0, anchor);
                    } else {
                        piece.lines.push(anchor);
                    }
                    append_removals(&mut result, piece, header.bytes);
                }
            }
            *remaining -= segment.len();
            if *remaining == 0 {
                runs.next();
            }
        }
        if numbered {
            result.push(part);
        }
    }
    Some(result)
}

/// A context line can separate two short removal runs. Keep it once,
/// and pack adjacent runs together instead of issuing a request per run.
fn append_removals<'a>(parts: &mut Vec<Chunk<'a>>, piece: Chunk<'a>, header: u64) {
    if let Some(last) = parts.last_mut()
        && matches!(last.scope, Scope::Removals)
    {
        let mut rows = piece.lines.as_slice();
        let mut extra = piece.bytes - header;
        if let Some((_, previous)) = last.lines.last()
            && std::ptr::eq(*previous, rows[0].1)
        {
            extra -= row_bytes(&rows[0]);
            rows = &rows[1..];
        }
        if last.bytes + extra <= PAYLOAD_MAX_BYTES {
            last.lines.extend_from_slice(rows);
            last.bytes += extra;
            return;
        }
    }
    parts.push(piece);
}

#[derive(Clone, Copy)]
enum Scope {
    File,
    Diff,
    Excerpt,
    Removals,
}

/// Pick the right scope sentence for this set of hunks.
///
/// Whole-file mode (every line is `Context`) tells the model to review the
/// whole file; diff mode (some line is `Added` or `Removed`) tells it to focus
/// on the marked lines and never report findings on removed lines. The
/// decision reads from the data so the caller cannot get a flag wrong; it is
/// sound because git never emits a hunk with no changed line, as noted on
/// [`Hunk::whole_file`].
fn scope(hunks: &[&Hunk]) -> Scope {
    if hunks
        .iter()
        .any(|h| h.lines.iter().any(|l| l.marker() != ' '))
    {
        Scope::Diff
    } else {
        Scope::File
    }
}

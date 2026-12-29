//! The two checks that need markdown's link grammar.
//!
//! Both work on a *blanked* copy of the line: inline code spans, well-formed
//! links, autolinks and raw HTML (found by the `html` module) are overwritten with spaces
//! before either check looks at it. Blanked rather than removed, so every surviving character
//! keeps its original column and a reported position points at the real line.
//!
//! The order is not arbitrary. Inline code is blanked first, because a
//! backticked `[text](url)` is a literal a reader is meant to type rather than
//! a link, so it must neither be consumed by the link scanner nor count toward
//! the bracket balance.

use std::ops::Range;

use crate::analysis::findings::Finding;
use crate::docs::{Check, Line, finding};
use crate::text::excerpt;

/// Longest URL echoed into a finding message.
///
/// The message lands in a terminal and the URL comes out of a file drep does
/// not control; a 2 KB data: URI would wrap the report off the screen, and a
/// URL holding an escape sequence would be interpreted by the terminal - which
/// is why the bounding goes through [`crate::text::excerpt`] rather than a
/// local truncation.
const URL_EXCERPT_MAX: usize = 60;

/// The schemes [`bare_url`] reports, each with its `://`.
const SCHEMES: [&[char]; 2] = [
    &['h', 't', 't', 'p', 's', ':', '/', '/'],
    &['h', 't', 't', 'p', ':', '/', '/'],
];

/// Reused across lines. Positions are Unicode scalar offsets in `chars`.
#[derive(Default)]
pub(super) struct Scratch {
    chars: Vec<char>,
    links: Vec<Range<usize>>,
}

/// Run the link checks over `line`.
///
/// Skipped entirely inside a code fence: a sample showing `[broken](` on
/// purpose is documentation, not a defect.
///
/// `html` is where raw HTML covers this line, as `html::spans` found it.
pub(super) fn check(
    line: &Line<'_>,
    html: &[Range<usize>],
    scratch: &mut Scratch,
    file_path: &str,
    out: &mut Vec<Finding>,
) {
    // Blanking replaces characters with spaces. It can never introduce a
    // bracket or a URL, so ordinary prose needs no character buffer.
    if line.in_html || !(line.text.contains(['[', ']']) || line.text.contains("http")) {
        return;
    }

    let Scratch { chars, links } = scratch;
    chars.clear();
    chars.extend(line.text.chars());
    blank_inline_code(chars);
    blank_links(chars, links);
    blank_autolinks(chars);
    for range in html {
        chars[range.clone()].fill(' ');
    }
    blank_reference_definition(chars);
    bare_url(line, chars, file_path, out);
    link_syntax(line, chars, file_path, out);
}

/// Overwrite every `` `code span` `` with spaces.
///
/// CommonMark's rule: a run of backticks opens a span, and the span ends at the
/// next run of *exactly* the same length, so ``` `` ` `` ``` shows a literal
/// backtick. A run with no such partner is plain text and scanning resumes
/// after it - treating it as opening a span that runs to end-of-line would
/// blank text that renders as itself, and a later run of another length can
/// still open a span of its own.
pub(super) fn blank_inline_code(chars: &mut [char]) {
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '`' {
            i += 1;
            continue;
        }
        let open = backtick_run(chars, i);
        let mut j = i + open;
        let mut close = None;
        while j < chars.len() {
            if chars[j] == '`' {
                let run = backtick_run(chars, j);
                if run == open {
                    close = Some(j + run);
                    break;
                }
                j += run;
            } else {
                j += 1;
            }
        }
        match close {
            Some(end) => {
                // A line ending stays one: the raw HTML scan reads a span
                // over several lines and must still see where each ends.
                for c in chars[i..end].iter_mut().filter(|c| **c != '\n') {
                    *c = ' ';
                }
                i = end;
            }
            None => i += open,
        }
    }
}

/// Length of the run of backticks starting at `start`.
fn backtick_run(chars: &[char], start: usize) -> usize {
    chars[start..].iter().take_while(|c| **c == '`').count()
}

/// Find links right to left so every opener gets its answer in constant
/// time, even when none of them close. Apply the matches left to right:
/// the outer link of a badge `[![alt](img)](href)` wins over its image.
fn blank_links(chars: &mut [char], matches: &mut Vec<Range<usize>>) {
    // Between two ')' characters only the leftmost candidate can win.
    // An earlier link can end before or after that group, never inside it.
    let mut candidate = None;
    let mut url_end = None;
    let mut link_end = None;
    let mut after_nested = None;
    for (i, ch) in chars.iter().enumerate().rev() {
        match ch {
            // A destination runs through the first closing parenthesis.
            ')' => {
                if let Some(span) = candidate.take() {
                    matches.push(span);
                }
                url_end = Some(i + 1);
            }
            ']' => {
                // This bracket either ends the label (only before a URL)
                // or closes a nested pair, in which case parsing continues
                // with the rest of the label immediately to its right.
                after_nested = link_end;
                link_end = if chars.get(i + 1) == Some(&'(') {
                    url_end
                } else {
                    None
                };
            }
            '[' => {
                if let Some(end) = link_end {
                    candidate = Some(i..end);
                }
                // One nesting level: an inner '[' consumes through the
                // next ']', irrespective of intervening openers.
                link_end = after_nested;
            }
            _ => {}
        }
    }
    let mut cursor = 0;
    for span in candidate.into_iter().chain(matches.drain(..).rev()) {
        if span.start >= cursor {
            cursor = span.end;
            chars[span].fill(' ');
        }
    }
}

/// Overwrite every `<https://...>` autolink with spaces.
///
/// An autolink is a link: CommonMark gives its URL as the link's label, so it is
/// the one place a URL is meant to be written bare, and "wrap it as `[text](url)`"
/// would change what renders. Only `http` and `https` autolinks are recognised,
/// because those are the only URLs [`bare_url`] reports; the URL inside one may
/// itself contain a second scheme, which is why the whole span is blanked rather
/// than only its first URL.
fn blank_autolinks(chars: &mut [char]) {
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '<'
            && let Some(end) = match_autolink(chars, i)
        {
            chars[i..=end].fill(' ');
            i = end;
        }
        i += 1;
    }
}

/// Match an autolink starting at `start`, returning the index of its `>`.
///
/// The URL runs to the first ASCII control character, space, `<` or `>`, and the
/// autolink is complete only when that character is the `>`: a space inside
/// (`<https://foo.bar/baz bim>`) or a missing close makes the text plain, and
/// the URL in it is as bare as any other.
fn match_autolink(chars: &[char], start: usize) -> Option<usize> {
    debug_assert_eq!(chars[start], '<');
    if !SCHEMES
        .iter()
        .any(|scheme| chars[start + 1..].starts_with(scheme))
    {
        return None;
    }
    (start + 1..chars.len())
        .find(|i| chars[*i].is_ascii_control() || matches!(chars[*i], ' ' | '<' | '>'))
        .filter(|end| chars[*end] == '>')
}

/// Overwrite the destination of a link reference definition with spaces.
///
/// `[ref]: https://example.com` declares a link target; the URL there is
/// *supposed* to be bare, and wrapping it in `[text](url)` would break the
/// definition. The Keep a Changelog footer is made entirely of reference
/// definitions, as are the link indexes at the bottom of many READMEs.
///
/// Only the destination is blanked. The `[ref]` half stays, so the bracket
/// balance check still sees a well-formed pair and a genuinely broken
/// definition is still caught.
fn blank_reference_definition(chars: &mut [char]) {
    let Some(open) = chars.iter().position(|c| !c.is_whitespace()) else {
        return;
    };
    if chars[open] != '[' {
        return;
    }
    // A label holds no brackets of its own, so the first `]` ends it - and a
    // stray `[` inside means this is not a definition at all.
    let Some(close) = (open + 1..chars.len()).find(|i| matches!(chars[*i], '[' | ']')) else {
        return;
    };
    if chars[close] != ']' || chars.get(close + 1) != Some(&':') {
        return;
    }
    let Some(destination) = (close + 2..chars.len()).find(|i| !chars[*i].is_whitespace()) else {
        return;
    };
    chars[destination..].fill(' ');
}

/// A URL written as itself rather than as a link.
///
/// Reported against `blanked`, so a URL inside a well-formed link or inside
/// backticks is already spaces and does not fire. Reported *per line* rather
/// than per URL; the blanking makes that honest because one link on the line
/// does not excuse a bare URL sitting beside it.
fn bare_url(line: &Line<'_>, blanked: &[char], file_path: &str, out: &mut Vec<Finding>) {
    let Some(start) = find_url(blanked) else {
        return;
    };
    let end = (start..blanked.len())
        .find(|i| blanked[*i].is_whitespace())
        .unwrap_or(blanked.len());
    let url: String = blanked[start..end].iter().collect();
    out.push(finding(
        Check::BareUrl,
        file_path,
        line.number,
        start as u32 + 1,
        format!("bare URL: {}", excerpt(&url, URL_EXCERPT_MAX)),
    ));
}

/// The first `http://` or `https://` that is followed by at least one
/// non-space character, with the length of its scheme.
///
/// The "at least one" is load-bearing: prose that mentions `https://` as a
/// literal string, with nothing after it, is not a URL anyone can follow.
fn find_url(chars: &[char]) -> Option<usize> {
    // Both schemes begin with `h`, so one character comparison rejects most
    // positions before any slice comparison on candidate lines.
    (0..chars.len()).find(|start| {
        chars[*start] == 'h'
            && SCHEMES.iter().any(|scheme| {
                chars[*start..].starts_with(scheme)
                    && chars
                        .get(start + scheme.len())
                        .is_some_and(|c| !c.is_whitespace())
            })
    })
}

/// Brackets or parentheses left unbalanced once the well-formed links are gone.
///
/// Counting over the raw line instead flags every prose parenthetical that
/// wraps onto a second line, which is most of them. The parenthesis half is
/// gated on a surviving `](` for the same reason in the other direction: a
/// sentence like "see the note (below" is bad prose, not broken markdown, and
/// this check has no business having an opinion about it.
fn link_syntax(line: &Line<'_>, blanked: &[char], file_path: &str, out: &mut Vec<Finding>) {
    let (mut open_square, mut close_square, mut open_round, mut close_round): (
        usize,
        usize,
        usize,
        usize,
    ) = (0, 0, 0, 0);
    let mut has_link_boundary = false;
    let mut prev = '\0';
    for &c in blanked {
        match c {
            '[' => open_square += 1,
            ']' => close_square += 1,
            '(' => {
                open_round += 1;
                if prev == ']' {
                    has_link_boundary = true;
                }
            }
            ')' => close_round += 1,
            _ => {}
        }
        prev = c;
    }
    // The counts reach the message, not just the comparison. A reader fixing
    // the line needs to know which way it is unbalanced, and a message that
    // depends only on `a != b` is one a miscounting implementation still
    // renders correctly.
    let detail = if open_square != close_square {
        format!("{open_square} `[` against {close_square} `]`")
    } else if has_link_boundary && open_round != close_round {
        format!("{open_round} `(` against {close_round} `)`")
    } else {
        return;
    };
    out.push(finding(
        Check::LinkSyntaxInvalid,
        file_path,
        line.number,
        1,
        format!("unbalanced link syntax: {detail}"),
    ));
}

#[test]
fn overlapping_openers_share_one_candidate_until_a_destination_can_end() {
    let mut spans = Vec::new();
    let mut chars = "[[[]](x)".chars().collect::<Vec<_>>();
    blank_links(&mut chars, &mut spans);
    assert!(chars.iter().all(|c| *c == ' '));
    let capacity = spans.capacity();
    let mut chars = format!("{}]](x)", "[".repeat(4096))
        .chars()
        .collect::<Vec<_>>();
    blank_links(&mut chars, &mut spans);
    assert_eq!(spans.capacity(), capacity);

    // A link that starts in another destination may lose to the
    // earlier link. A candidate after the closing ')' must survive.
    let mut chars = "[a]([b)[[c]](x)".chars().collect::<Vec<_>>();
    blank_links(&mut chars, &mut spans);
    assert!(chars.iter().all(|c| *c == ' '));
}

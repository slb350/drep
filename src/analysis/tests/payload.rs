//! `payload::render`: criteria 19-26.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::analysis::payload::{PAYLOAD_MAX_BYTES, render};
use crate::diff::hunks::{Hunk, HunkLine};
use crate::languages;
use crate::languages::spec::LanguageSupport;

/// The Rust entry from the registry.
///
/// `render` takes a `LanguageSupport` rather than a name, so these tests
/// cannot pass a string that drifts from what the registry would say. The
/// payload header therefore reads `Rust` (the `display_name`), never `rust`
/// (the registry key).
fn rust() -> &'static LanguageSupport {
    languages::detect(Path::new("probe.rs")).expect("rust is a registered language")
}

fn context(text: &str) -> HunkLine {
    HunkLine::Context(text.to_owned())
}

fn added(text: &str) -> HunkLine {
    HunkLine::Added(text.to_owned())
}

fn removed(text: &str) -> HunkLine {
    HunkLine::Removed(text.to_owned())
}

#[test]
fn empty_hunk_slice_returns_none() {
    assert!(render(rust(), &[]).is_none());
}

#[test]
fn a_known_hunk_matches_the_exact_payload_text() {
    // The format contract. Asserting the whole string — not a contains —
    // because a `contains` would let any text that happens to mention
    // the right tokens pass, even if the gutter or the scope sentence
    // were subtly wrong.
    let hunk = Hunk {
        file_path: PathBuf::from("src/lib.rs"),
        old_start: 11,
        old_count: 4,
        new_start: 12,
        new_count: 5,
        lines: vec![
            context("fn compute(xs: &[u32]) -> u32 {"),
            context("    let mut total = 0;"),
            removed("    let total = xs.iter().sum();"),
            added("    for x in xs {"),
            added("        total += x;"),
            added("    }"),
            context("    total"),
            context("}"),
        ],
    };

    let payload = render(rust(), std::slice::from_ref(&hunk)).expect("render");

    let expected = "\
File: src/lib.rs
Language: Rust

Review the lines marked `+`. Lines with no marker are unchanged context. Lines marked `-` were removed and have no line number; do not report findings on them. Report each finding using the line number shown in the gutter.

     12 | fn compute(xs: &[u32]) -> u32 {
     13 |     let mut total = 0;
-       |     let total = xs.iter().sum();
+    14 |     for x in xs {
+    15 |         total += x;
+    16 |     }
     17 |     total
     18 | }
";
    assert_eq!(payload.text, expected);
}

#[test]
fn removed_line_renders_with_six_spaces_and_does_not_consume_a_number() {
    let hunk = Hunk {
        file_path: PathBuf::from("counter.rs"),
        old_start: 9,
        old_count: 4,
        new_start: 10,
        new_count: 3,
        lines: vec![context("before"), removed("deleted"), context("after")],
    };

    let payload = render(rust(), std::slice::from_ref(&hunk)).expect("render");

    assert!(
        payload.text.contains("-       | deleted"),
        "the removed line must use six spaces where the number goes, got:\n{}",
        payload.text
    );
    assert!(
        payload.text.contains("     11 | after"),
        "the Context after the Removed line must carry the number the Removed line did not consume, got:\n{}",
        payload.text
    );
}

#[test]
fn valid_lines_uses_file_line_numbers_not_payload_relative_indices() {
    let hunk = Hunk {
        file_path: PathBuf::from("anchored.rs"),
        old_start: 199,
        old_count: 1,
        new_start: 200,
        new_count: 1,
        lines: vec![context("hi")],
    };

    let payload = render(rust(), std::slice::from_ref(&hunk)).expect("render");

    assert!(
        payload.valid_lines.contains(&200),
        "expected 200 in valid_lines, got {:?}",
        payload.valid_lines
    );
    assert!(
        !payload.valid_lines.contains(&1),
        "1 must not appear in valid_lines (payload-relative numbering), got {:?}",
        payload.valid_lines
    );
}

#[test]
fn valid_lines_contains_context_and_added_numbers_only() {
    let hunk = Hunk {
        file_path: PathBuf::from("mix.rs"),
        old_start: 9,
        old_count: 4,
        new_start: 10,
        new_count: 3,
        // The trailing `removed` is load-bearing. A removed line in the
        // *middle* of a hunk shares `current_number` with the numbered line
        // that follows it, so an implementation that wrongly inserted a
        // number for removed lines would be indistinguishable from the
        // correct one - the number lands in the set either way. Only a
        // removed line with no numbered line after it exposes the bug, by
        // contributing a number that is one past the end of the hunk.
        lines: vec![
            context("c1"),
            added("a1"),
            removed("r1"),
            context("c2"),
            removed("r2"),
        ],
    };

    let payload = render(rust(), std::slice::from_ref(&hunk)).expect("render");

    let expected: BTreeSet<u32> = [10, 11, 12].into_iter().collect();
    assert_eq!(
        payload.valid_lines, expected,
        "valid_lines should contain context and added numbers in file order, \
         no removed number - in particular not 13, which is what a trailing \
         removed line would contribute if removals were numbered"
    );
}

#[test]
fn two_hunks_with_a_gap_emit_a_single_omission_line() {
    let hunk_a = Hunk {
        file_path: PathBuf::from("wide.rs"),
        old_start: 1,
        old_count: 30,
        new_start: 1,
        new_count: 30,
        lines: (1..=30)
            .map(|n| context(&format!("line {n}")))
            .collect::<Vec<_>>(),
    };
    let hunk_b = Hunk {
        file_path: PathBuf::from("wide.rs"),
        old_start: 100,
        old_count: 1,
        new_start: 73,
        new_count: 1,
        lines: vec![context("line 73")],
    };

    let payload = render(rust(), &[hunk_a, hunk_b.clone()]).expect("render");

    let expected = "... 42 lines omitted ...\n";
    let occurrences = payload.text.matches(expected).count();
    assert_eq!(
        occurrences, 1,
        "expected exactly one gap line of `... 42 lines omitted ...`, got:\n{}",
        payload.text
    );
    assert!(
        payload.valid_lines.contains(&73),
        "valid_lines should include the second hunk's line"
    );
}

#[test]
fn adjacent_hunks_produce_no_omission_line() {
    let hunk_a = Hunk {
        file_path: PathBuf::from("touches.rs"),
        old_start: 1,
        old_count: 5,
        new_start: 1,
        new_count: 5,
        lines: (1..=5)
            .map(|n| context(&format!("line {n}")))
            .collect::<Vec<_>>(),
    };
    let hunk_b = Hunk {
        file_path: PathBuf::from("touches.rs"),
        old_start: 10,
        old_count: 1,
        new_start: 6,
        new_count: 1,
        lines: vec![context("line 6")],
    };

    let payload = render(rust(), &[hunk_a, hunk_b]).expect("render");

    assert!(
        !payload.text.contains("lines omitted"),
        "adjacent hunks must not produce an omission line, got:\n{}",
        payload.text
    );
}

#[test]
fn whole_file_uses_the_whole_file_scope_sentence_diff_uses_marked_lines() {
    // Both sentences are asserted in the same test, by their exact text,
    // so a single hardcoded sentence cannot satisfy both.
    let whole = Hunk::whole_file(PathBuf::from("solo.rs"), "alpha\nbeta\ngamma");
    let diff_hunk = Hunk {
        file_path: PathBuf::from("delta.rs"),
        old_start: 0,
        old_count: 0,
        new_start: 1,
        new_count: 1,
        lines: vec![added("brand new")],
    };

    let whole_payload = render(rust(), std::slice::from_ref(&whole)).expect("whole render");
    let diff_payload = render(rust(), std::slice::from_ref(&diff_hunk)).expect("diff render");

    assert!(
        whole_payload.text.contains(
            "Review the entire file. Report each finding using the line number shown in the gutter."
        ),
        "whole-file payload must use the whole-file scope sentence, got:\n{}",
        whole_payload.text
    );
    assert!(
        diff_payload.text.contains(
            "Review the lines marked `+`. Lines with no marker are unchanged context. \
             Lines marked `-` were removed and have no line number; do not report findings \
             on them. Report each finding using the line number shown in the gutter."
        ),
        "diff payload must use the marked-lines scope sentence, got:\n{}",
        diff_payload.text
    );
}

/// The documented ceilings are what the docs say they are.
///
/// A change-detector by design, and the only thing that can observe them: a
/// limit is an input to behaviour no other assertion reaches, so `cargo
/// mutants` can rewrite `256 * 1024` to `256 + 1024` with every other test
/// still green. Both numbers carry a stated rationale, and the *relationship*
/// between them is load-bearing - the read guard must never sit below the
/// payload ceiling, or paths mode would reject a file whose payload would have
/// fit.
#[test]
fn the_documented_size_ceilings_hold_their_stated_values() {
    use crate::cli::check::input::READ_MAX_BYTES;

    assert_eq!(PAYLOAD_MAX_BYTES, 262_144, "256 KiB, per its doc comment");
    assert_eq!(READ_MAX_BYTES, 8_388_608, "8 MiB, per its doc comment");
    // The ordering between them is asserted at compile time in
    // `cli::check::input`; clippy rejects it here because both are consts, and
    // a build failure is a better home for the invariant than a test anyway.
}

#[test]
fn render_within_enforces_exact_boundary_and_reports_exact_byte_count() {
    use crate::analysis::payload::{RenderOutcome, render_within};

    let hunk = Hunk::whole_file(PathBuf::from("bound.rs"), "alpha\nbeta\ngamma\n");
    let full = render(rust(), std::slice::from_ref(&hunk)).expect("full render");
    let exact = full.text.len() as u64;

    assert_eq!(
        render_within(rust(), std::slice::from_ref(&hunk), exact),
        Some(RenderOutcome::Ready(full.text)),
        "a payload at the exact limit must succeed with its text intact"
    );
    assert_eq!(
        render_within(rust(), std::slice::from_ref(&hunk), exact - 1),
        Some(RenderOutcome::TooLarge { bytes: exact }),
        "one byte over the limit must report TooLarge with the exact rendered byte count"
    );
}

#[test]
fn overlapping_hunks_keep_only_the_numbers_actually_shown() {
    let mut first = Hunk::whole_file("main.rs".into(), "one\ntwo\nthree\n");
    first.lines.push(removed("old"));
    let mut overlap = Hunk::whole_file("main.rs".into(), "two\nthree\n");
    overlap.new_start = 2;
    let mut last = Hunk::whole_file("main.rs".into(), "last\n");
    last.new_start = 7;

    let payload = render(rust(), &[last, overlap, first]).unwrap();
    assert_eq!(payload.valid_lines, BTreeSet::from([1, 2, 3, 7]));
    assert_eq!(payload.text.matches("     2 | two").count(), 2);
}

#[test]
fn bounded_count_includes_wide_gutters_gaps_and_removed_utf8_after_overflow() {
    use crate::analysis::payload::{RenderOutcome, render_within};

    let mut first = Hunk::whole_file("wide.rs".into(), "first\n");
    first.new_start = 999_999;
    first.lines.extend([removed("π"), added("🚀")]);
    let mut last = Hunk::whole_file("wide.rs".into(), "last\nagain\n");
    last.new_start = u32::MAX;
    let hunks = [last, first];
    let payload = render(rust(), &hunks).unwrap();
    assert!(payload.text.ends_with(concat!(
        " 999999 | first\n-       | π\n+1000000 | 🚀\n",
        "... 4293967294 lines omitted ...\n",
        " 4294967295 | last\n 4294967295 | again\n"
    )));
    assert_eq!(
        payload.valid_lines,
        BTreeSet::from([999_999, 1_000_000, u32::MAX])
    );
    let bytes = payload.text.len() as u64;
    for limit in [0, bytes - 1] {
        assert_eq!(
            render_within(rust(), &hunks, limit),
            Some(RenderOutcome::TooLarge { bytes })
        );
    }
}

#[test]
fn a_complete_replacement_can_anchor_removals_to_a_short_added_line() {
    use crate::analysis::payload::chunks;
    let hunks = [Hunk {
        file_path: "replaced.rs".into(),
        old_start: 1,
        new_start: 1,
        old_count: 2,
        new_count: 2,
        lines: vec![
            removed(&"a".repeat(150_000)),
            removed(&"b".repeat(150_000)),
            added(&"x".repeat(150_000)),
            added("replacement()"),
        ],
    }];
    let parts = chunks(rust(), &hunks);
    assert_eq!(parts.len(), 3);
    for (part, prefix) in parts.iter().zip(["a", "b"]) {
        let text = part.render(&hunks[0].file_path, rust());
        assert!(text.contains(&format!("-       | {prefix}")));
        assert!(text.ends_with("+     2 | replacement()\n"));
        assert_eq!(part.valid_lines(), [2].into());
    }
    assert_eq!(parts[2].valid_lines(), [1, 2].into());
    assert!(parts[2].removal_blocks().next().is_none());
}

#[test]
fn deletion_blocks_keep_local_references_beside_unrelated_additions() {
    use crate::analysis::payload::chunks;
    let hunks = [Hunk {
        file_path: "sections.rs".into(),
        old_start: 1,
        new_start: 1,
        old_count: 5,
        new_count: 4,
        lines: vec![
            context("left"),
            removed("first()"),
            context(&"x".repeat(300_000)),
            removed("second()"),
            context("right"),
            added("other()"),
        ],
    }];
    let parts = chunks(rust(), &hunks);
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0].valid_lines(), [1, 3, 4].into());
    let text = parts[0].render(&hunks[0].file_path, rust());
    assert!(text.contains("      1 | left\n-       | first()\n"));
    assert!(text.contains("-       | second()\n      3 | right\n"));
    assert!(text.ends_with("+     4 | other()\n"));
    assert_eq!(text.matches("Review removals").count(), 2);
    assert!(text.contains("Review additions"));
    assert!(!text.contains("xxxx"));
}

#[test]
fn additions_share_capacity_across_context_gaps() {
    let line = added(&"a".repeat(100_000));
    let hunks = [Hunk {
        file_path: "wide.rs".into(),
        old_start: 1,
        new_start: 1,
        old_count: 1,
        new_count: 5,
        lines: vec![
            line.clone(),
            context("gap"),
            line.clone(),
            line.clone(),
            line,
        ],
    }];
    let parts = crate::analysis::payload::chunks(rust(), &hunks);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].valid_lines(), [1, 3].into());
    assert_eq!(parts[1].valid_lines(), [4, 5].into());
}

#[tokio::test]
async fn a_mixed_request_leaves_unrelated_addition_acknowledgements_intact() {
    use crate::analysis::acknowledgements::{Store, apply_analyzed};
    let server = crate::test_support::server_returning(&[r#"{"issues":[
        {"line":1,"message":"first","severity":"high"},
        {"line":200,"message":"second","severity":"high"}]}"#])
    .await;
    let (analyzer, _dir) = super::support::analyzer_for(&server);
    let mut hunks = vec![
        Hunk {
            file_path: "sections.rs".into(),
            old_start: 1,
            new_start: 1,
            old_count: 3,
            new_count: 2,
            lines: vec![
                context("left"),
                removed("old()"),
                context(&"x".repeat(300_000)),
            ],
        },
        Hunk {
            file_path: "sections.rs".into(),
            old_start: 200,
            new_start: 200,
            old_count: 0,
            new_count: 1,
            lines: vec![added("other()")],
        },
    ];
    let mut first = analyzer.analyze_file(&hunks).await.findings;
    apply_analyzed(&mut first, std::slice::from_ref(&hunks), &Store::default());
    assert_eq!(first.len(), 2);
    let mut store = Store::default();
    for finding in first {
        store.insert(finding.fingerprint.unwrap());
    }
    hunks[0].lines[1] = removed("changed()");
    let mut again = analyzer.analyze_file(&hunks).await.findings;
    apply_analyzed(&mut again, &[hunks], &store);
    assert_eq!(again.iter().map(|f| f.line).collect::<Vec<_>>(), [1]);
    assert_eq!(crate::test_support::request_count(&server).await, 2);
}

#[test]
fn contiguous_removals_get_one_reference_and_use_their_exact_header() {
    let hunks = [Hunk {
        file_path: "sections.rs".into(),
        old_start: 1,
        new_start: 1,
        old_count: 3,
        new_count: 1,
        lines: vec![
            removed(&"a".repeat(130_952)),
            removed(&"b".repeat(130_952)),
            context("s"),
        ],
    }];
    let parts = crate::analysis::payload::chunks(rust(), &hunks);
    assert_eq!(parts.len(), 1);
    let text = parts[0].render(&hunks[0].file_path, rust());
    assert_eq!(text.matches(" | s\n").count(), 1);
}

#[test]
fn a_replacement_reference_never_shares_a_request_with_its_ordinary_review() {
    let hunks = [Hunk {
        file_path: "x.rs".into(),
        old_start: 1,
        new_start: 1,
        old_count: 1,
        new_count: 1,
        lines: vec![removed(&"a".repeat(261_882)), added("a")],
    }];
    let parts = crate::analysis::payload::chunks(rust(), &hunks);
    assert_eq!(parts.len(), 2);
    assert!(
        parts[0]
            .render(&hunks[0].file_path, rust())
            .contains("for reference")
    );
    assert!(
        !parts[1]
            .render(&hunks[0].file_path, rust())
            .contains("for reference")
    );
}

#[test]
fn one_request_has_only_one_removal_block_per_anchor() {
    let hunks = [Hunk {
        file_path: "replace.rs".into(),
        old_start: 1,
        new_start: 1,
        old_count: 4,
        new_count: 2,
        lines: vec![
            context(&"s".repeat(60_000)),
            removed(&"a".repeat(200_000)),
            removed(&"b".repeat(45_000)),
            removed(&"c".repeat(50_000)),
            added(&"d".repeat(220_000)),
        ],
    }];
    let parts = crate::analysis::payload::chunks(rust(), &hunks);
    assert_eq!(parts.len(), 3);
    let blocks: Vec<_> = parts[1].removal_blocks().collect();
    assert_eq!(blocks.len(), 1);
    assert_eq!(blocks[0].len(), 3);
    assert_eq!(blocks[0][0].0, Some(1));
    assert!(blocks[0][1].1.content().starts_with('b'));
    assert!(blocks[0][2].1.content().starts_with('c'));
}

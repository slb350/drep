//! The payload size ceiling, enforced for every input mode.
//!
//! `PAYLOAD_MAX_BYTES` used to be `WHOLE_FILE_MAX_BYTES` in `cli::check` and
//! was consulted only during paths-mode input resolution. `--staged` and
//! `--diff` — the two modes a commit gate actually runs in — never saw it, so
//! a newly-added multi-megabyte file was rendered whole and sent to the model.
//! These tests reach the analyzer through hunks, which is the shape both diff
//! modes produce, so they fail against the old placement.

use std::path::{Path, PathBuf};

use wiremock::MockServer;

use crate::analysis::payload::{PAYLOAD_MAX_BYTES, render};
use crate::analysis::result::FailureReason;
use crate::diff::hunks::{Hunk, HunkLine};
use crate::languages;
use crate::test_support::{request_count, server_returning};

use super::support::analyzer_for;

/// One hunk with the requested number of added lines.
///
/// Built from added lines rather than a single enormous line so it looks like
/// a real new file to every layer in between; each line costs its content plus
/// the gutter the payload renderer writes.
fn added_lines_hunk(file_path: &str, lines: usize) -> Vec<Hunk> {
    let body: Vec<HunkLine> = (0..lines)
        .map(|i| HunkLine::Added(format!("value_{i} = \"{}\"", "x".repeat(64))))
        .collect();
    vec![Hunk {
        file_path: PathBuf::from(file_path),
        old_start: 0,
        old_count: 0,
        new_start: 1,
        new_count: lines as u32,
        lines: body,
    }]
}

async fn prompts(server: &MockServer) -> Vec<String> {
    server
        .received_requests()
        .await
        .unwrap()
        .into_iter()
        .map(|request| {
            let body: serde_json::Value = request.body_json().unwrap();
            let text = crate::test_support::user_prompt(&body).unwrap();
            assert!(text.len() as u64 <= PAYLOAD_MAX_BYTES);
            text.to_owned()
        })
        .collect()
}

#[tokio::test]
async fn trim_context_before_splitting_a_generated_diff() {
    let server = server_returning(&[r#"{"issues":[
        {"line":11,"severity":"high","message":"absent context"},
        {"line":12,"severity":"high","message":"first change"},
        {"line":15,"severity":"high","message":"last change"}]}"#])
    .await;
    let (analyzer, _dir) = analyzer_for(&server);
    let hunks = [Hunk {
        file_path: "packages/cli/bundled_docs.blood".into(),
        old_start: 11,
        new_start: 11,
        old_count: 5,
        new_count: 5,
        lines: vec![
            HunkLine::Context("unchanged".repeat(6_666)),
            HunkLine::Removed("old1".repeat(10_000)),
            HunkLine::Removed("old2".repeat(10_000)),
            HunkLine::Added("new1".repeat(10_000)),
            HunkLine::Added("new2".repeat(10_000)),
            HunkLine::Context("separator".into()),
            HunkLine::Removed("old3".repeat(10_000)),
            HunkLine::Added("new3".repeat(10_000)),
        ],
    }];
    let result = analyzer.analyze_file(&hunks).await;
    assert!(result.failed_files.is_empty(), "{:?}", result.failed_files);
    assert_eq!(result.dropped_out_of_range, 1);
    assert_eq!(
        result.findings.iter().map(|f| f.line).collect::<Vec<_>>(),
        [12, 15]
    );
    let sent = prompts(&server).await;
    assert_eq!(sent.len(), 1);
    assert!(sent[0].starts_with("File: packages/cli/bundled_docs.blood\nLanguage: Blood\n"));
    assert!(!sent[0].contains("unchangedunchanged"));
    for marker in [
        "-       | old1",
        "-       | old2",
        "+    12 | new1",
        "+    13 | new2",
        "-       | old3",
        "+    15 | new3",
    ] {
        assert!(sent[0].contains(marker), "missing {marker}");
    }
}

#[tokio::test]
async fn split_a_single_hunk_without_losing_lines_or_accepting_cross_chunk_findings() {
    let server = server_returning(&[r#"{"issues":[
        {"line":1,"severity":"high","message":"first"},
        {"line":3500,"severity":"high","message":"last"}]}"#])
    .await;
    let (analyzer, _dir) = analyzer_for(&server);
    let hunks = added_lines_hunk("src/huge.py", 3500);
    let result = analyzer.analyze_file(&hunks).await;
    assert!(result.failed_files.is_empty(), "{:?}", result.failed_files);
    assert_eq!(result.dropped_out_of_range, 2);
    assert_eq!(
        result.findings.iter().map(|f| f.line).collect::<Vec<_>>(),
        [1, 3500]
    );
    let mut sent = prompts(&server).await;
    assert_eq!(sent.len(), 2);
    sent.sort_by_key(|text| !text.contains("+     1 | "));
    let rows = |text: &str| {
        text.lines()
            .filter(|s| s.starts_with('+'))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let full = render(languages::detect(Path::new("src/huge.py")).unwrap(), &hunks).unwrap();
    assert_eq!(
        sent.iter().flat_map(|s| rows(s)).collect::<Vec<_>>(),
        rows(&full.text)
    );
    assert_eq!(analyzer.chain().providers()[0].served(), 1);
    let analyzer = analyzer.with_cache_only(true);
    let cached = analyzer.analyze_file(&hunks).await;
    assert_eq!(analyzer.chain().providers()[0].served(), 2);
    assert_eq!(cached.findings, result.findings);
    assert!(cached.failed_files.is_empty());
    let groups = [hunks];
    let preflight = analyzer.start(&groups).await;
    assert!(!preflight.has_misses());
    assert_eq!(preflight.result.findings, result.findings);
    assert_eq!(request_count(&server).await, 2);
}

#[tokio::test]
async fn a_late_unsplittable_line_and_an_oversized_whole_file_fail_before_any_request() {
    let server = MockServer::start().await;
    let (analyzer, _dir) = analyzer_for(&server);
    let mut hunks = added_lines_hunk("huge.py", 3500);
    hunks[0].lines.push(HunkLine::Removed("🦀".repeat(65_536)));
    let whole = vec![Hunk::whole_file("huge.py".into(), &"x\n".repeat(25_000))];
    for input in [&hunks, &whole] {
        let bytes = render(languages::detect(Path::new("huge.py")).unwrap(), input)
            .unwrap()
            .text
            .len() as u64;
        let result = analyzer.analyze_file(input).await;
        assert_eq!(
            result.failed_files.get(Path::new("huge.py")),
            Some(&FailureReason::PayloadTooLarge {
                bytes,
                limit: PAYLOAD_MAX_BYTES
            })
        );
    }
    assert_eq!(request_count(&server).await, 0);
}

/// Hunks whose rendered payload is **exactly** `target` bytes.
///
/// The comparison is `>`, so only a fixture sitting on the boundary can tell it
/// from `>=`. Built by rendering a one-line hunk to measure the fixed overhead
/// (header, scope sentence, gutter) and then padding that line by the
/// remainder — content is written into the payload verbatim, so one added byte
/// of content is one added byte of payload.
fn hunks_rendering_to_exactly(file_path: &str, target: u64) -> Vec<Hunk> {
    let build = |width: usize| {
        vec![Hunk {
            file_path: PathBuf::from(file_path),
            old_start: 0,
            old_count: 0,
            new_start: 1,
            new_count: 1,
            lines: vec![HunkLine::Added("b".repeat(width))],
        }]
    };
    let language = languages::detect(Path::new(file_path)).expect("a registered language");
    let overhead = render(language, &build(0))
        .expect("a non-empty hunk renders")
        .text
        .len() as u64;
    let padding = target
        .checked_sub(overhead)
        .expect("target must leave room for the payload's fixed overhead");
    let hunks = build(padding as usize);

    let actual = render(language, &hunks)
        .expect("a non-empty hunk renders")
        .text
        .len() as u64;
    assert_eq!(
        actual, target,
        "the fixture must sit exactly on the boundary, or it cannot \
         distinguish `>` from `>=`"
    );
    hunks
}

/// A payload of exactly `PAYLOAD_MAX_BYTES` is sent; one byte more is not.
///
/// Pins the comparison itself. Both halves in one test because either alone
/// admits a wrong operator: the accept half alone passes for a check that never
/// fires, and the reject half alone passes for `>=`.
#[tokio::test]
async fn a_payload_exactly_at_the_ceiling_is_sent_and_one_byte_over_is_not() {
    let server = MockServer::start().await;
    let (analyzer, _dir) = analyzer_for(&server);

    let exact = hunks_rendering_to_exactly("src/exact.py", PAYLOAD_MAX_BYTES);
    let result = analyzer.analyze_file(&exact).await;
    assert!(
        !matches!(
            result.failed_files.get(&PathBuf::from("src/exact.py")),
            Some(FailureReason::PayloadTooLarge { .. })
        ),
        "a payload of exactly the limit is within it"
    );
    assert_eq!(
        request_count(&server).await,
        1,
        "the boundary payload must reach the endpoint"
    );

    let over = hunks_rendering_to_exactly("src/over.py", PAYLOAD_MAX_BYTES + 1);
    let result = analyzer.analyze_file(&over).await;
    match result.failed_files.get(&PathBuf::from("src/over.py")) {
        Some(FailureReason::PayloadTooLarge { bytes, limit }) => {
            assert_eq!(*bytes, PAYLOAD_MAX_BYTES + 1);
            assert_eq!(*limit, PAYLOAD_MAX_BYTES);
        }
        other => panic!("one byte over the limit must fail; got {other:?}"),
    }
    assert_eq!(
        request_count(&server).await,
        1,
        "still one: the over-limit payload must not have been sent"
    );
}

/// A payload comfortably under the ceiling is still sent.
///
/// Without this the ceiling could be implemented as "always too large" and the
/// test above would pass.
#[tokio::test]
async fn a_payload_under_the_ceiling_is_still_sent() {
    let server = MockServer::start().await;
    let (analyzer, _dir) = analyzer_for(&server);

    let hunks = added_lines_hunk("src/small.py", 10);
    let result = analyzer.analyze_file(&hunks).await;

    assert!(
        !matches!(
            result.failed_files.get(&PathBuf::from("src/small.py")),
            Some(FailureReason::PayloadTooLarge { .. })
        ),
        "a small payload must not be rejected for size"
    );
    assert_eq!(
        request_count(&server).await,
        1,
        "a payload under the ceiling must reach the endpoint"
    );
}

#[tokio::test]
async fn fresh_oversize_input_still_reports_its_size_after_demotion() {
    let server = crate::test_support::server_failing_with(401).await;
    let (analyzer, _dir) = analyzer_for(&server);
    let normal = added_lines_hunk("src/small.py", 1);
    let over = hunks_rendering_to_exactly("src/over.py", PAYLOAD_MAX_BYTES + 1);
    analyzer.analyze_files_live(&[&normal]).await;
    assert!(analyzer.chain().providers()[0].is_down());
    let result = analyzer.analyze_files_live(&[&over]).await;
    assert_eq!(
        result.failed_files.get(Path::new("src/over.py")),
        Some(&FailureReason::PayloadTooLarge {
            bytes: PAYLOAD_MAX_BYTES + 1,
            limit: PAYLOAD_MAX_BYTES,
        })
    );
    assert_eq!(request_count(&server).await, 1);
}

#[tokio::test]
async fn invalid_fresh_files_need_no_provider_permit() {
    let server = MockServer::start().await;
    let (analyzer, _dir) = analyzer_for(&server);
    let limiter = analyzer.chain().providers()[0].limiter();
    let mut held = Vec::new();
    for _ in 0..limiter.available() {
        held.push(limiter.acquire().await);
    }
    let ignored = added_lines_hunk("src/ignore.txt", 1);
    let over = hunks_rendering_to_exactly("src/over.py", PAYLOAD_MAX_BYTES + 1);
    let groups: &[&[Hunk]] = &[&[], &ignored, &over];
    let mut review = std::pin::pin!(analyzer.analyze_files_live(groups));
    let std::task::Poll::Ready(result) = futures::poll!(review.as_mut()) else {
        panic!("empty, unsupported and oversized inputs cannot use a permit");
    };
    assert_eq!(result.failed_files.len(), 1);
    assert!(matches!(
        result.failed_files.get(Path::new("src/over.py")),
        Some(FailureReason::PayloadTooLarge { .. })
    ));
    assert_eq!(request_count(&server).await, 0);
}

#[tokio::test]
async fn excerpts_accept_exact_fit_and_keep_all_rows_across_repeated_splits() {
    let server = server_returning(&[r#"{"issues":[]}"#]).await;
    let (analyzer, _dir) = analyzer_for(&server);
    let mut hunks = hunks_rendering_to_exactly("src/wide.py", PAYLOAD_MAX_BYTES);
    let mut later = hunks[0].clone();
    // Fill the first part with two rows. The second row exactly fits the
    // remaining space, so a premature split would create a fourth request.
    let extra = "+     2 | end\n".len();
    let width = hunks[0].lines[0].content().len() - extra;
    hunks[0].lines = vec![
        HunkLine::Added("b".repeat(width)),
        HunkLine::Added("end".into()),
    ];
    hunks[0].new_count = 2;
    later.new_start = 1_000_000;
    // An extra gutter digit, with one byte less content, then a third part.
    let width = later.lines[0].content().len() - 1;
    later.new_count = 2;
    later.lines = vec![
        HunkLine::Added("é".repeat(width / 2) + &"z".repeat(width % 2)),
        HunkLine::Added("tail".into()),
    ];
    hunks.insert(0, later);
    let language = languages::detect(Path::new("src/wide.py")).unwrap();
    let parts = crate::analysis::payload::chunks(language, &hunks);
    assert_eq!(parts[0].valid_lines(), [1, 2].into());
    let result = analyzer.analyze_files_live(&[&hunks]).await;
    assert!(result.failed_files.is_empty(), "{:?}", result.failed_files);
    let sent = prompts(&server).await;
    assert_eq!(sent.len(), 3);
    // With two parts, counting only repeated answers also yields one file.
    let provider = &analyzer.chain().providers()[0];
    assert_eq!(provider.served_requests(), 3);
    assert_eq!(provider.served(), 1);
    assert_eq!(
        sent.iter()
            .filter(|s| s.len() as u64 == PAYLOAD_MAX_BYTES)
            .count(),
        2
    );
    assert!(sent.iter().any(|s| s.contains("+1000000 | é")));
    assert!(sent.iter().any(|s| s.ends_with("+1000001 | tail\n")));
}

#[tokio::test]
async fn malformed_chunk_fails_the_file_and_outranks_a_sibling_cache_miss() {
    use crate::analysis::prompt::build_analysis_prompt;

    let server =
        server_returning(&[r#"{"issues":[{"line":1,"severity":"high","message":"first"}]}"#]).await;
    crate::test_support::reply_matching(&server, "brokenbroken", r#"{"issues":false}"#).await;
    let (analyzer, _dir) = analyzer_for(&server);
    let mut hunks = added_lines_hunk("partial.py", 2);
    hunks[0].lines = vec![
        HunkLine::Added("a".repeat(150_000)),
        HunkLine::Added("broken".repeat(25_000)),
    ];
    let result = analyzer.analyze_file(&hunks).await;
    let path = Path::new("partial.py");
    assert_eq!(result.findings.len(), 1);
    assert!(matches!(
        result.failed_files.get(path),
        Some(FailureReason::MalformedFinding(_))
    ));
    let analyzer = analyzer.with_cache_only(true);
    let miss = analyzer.analyze_file(&hunks).await;
    assert_eq!(miss.findings, result.findings);
    assert_eq!(miss.failed_files.get(path), Some(&FailureReason::CacheMiss));

    let bad = prompts(&server)
        .await
        .into_iter()
        .find(|s| s.contains("brokenbroken"))
        .unwrap();
    let system = build_analysis_prompt(languages::detect(path).unwrap());
    let key = analyzer.chain().providers()[0].cache_key(&analyzer.cache, &system, &bad);
    analyzer
        .cache
        .put(&key, &serde_json::json!({"issues":false}))
        .unwrap();
    hunks[0].lines[0] = HunkLine::Added("c".repeat(150_000));
    let groups = [hunks];
    let pass = analyzer.start(&groups).await;
    assert!(pass.has_misses());
    assert_eq!(pass.result.failed_files, result.failed_files);
    let (cached, live) = pass.review(&analyzer).await;
    assert_eq!(cached.failed_files, result.failed_files);
    assert_eq!(live.findings, result.findings);
    assert!(live.failed_files.is_empty());
    assert_eq!(request_count(&server).await, 3);
}

#[tokio::test]
async fn deletion_only_excerpts_retain_a_numbered_location_or_fail_before_sending() {
    let server = server_returning(&[
        r#"{"issues":[{"line":42,"severity":"high","message":"missing call"}]}"#,
    ])
    .await;
    let (analyzer, _dir) = analyzer_for(&server);
    let mut hunks = [Hunk {
        file_path: "delete.py".into(),
        old_start: 42,
        new_start: 42,
        old_count: 3,
        new_count: 1,
        lines: vec![
            HunkLine::Removed("a".repeat(150_000)),
            HunkLine::Removed("b".repeat(150_000)),
            HunkLine::Context("consume()".into()),
        ],
    }];
    let result = analyzer.analyze_file(&hunks).await;
    let sent = prompts(&server).await;
    assert_eq!(sent.len(), 2);
    for text in sent {
        assert!(text.contains("removals"));
        assert!(text.ends_with("     42 | consume()\n"));
    }
    assert!(result.failed_files.is_empty());
    assert_eq!(result.dropped_out_of_range, 0);
    // Two removal requests can cite the same surviving line. Acknowledging
    // one must not hide the other or survive a change to the removed code.
    use crate::analysis::acknowledgements::{Store, apply, apply_analyzed};
    let source = [hunks.to_vec()];
    let mut first = result.findings;
    apply_analyzed(&mut first, &source, &Store::default());
    assert_eq!(first.len(), 2);
    let mut store = Store::default();
    store.insert(first[0].fingerprint.clone().unwrap());
    let mut replay = analyzer.analyze_file(&hunks).await.findings;
    apply_analyzed(&mut replay, &source, &store);
    assert_eq!(replay, first[1..]);
    let mut changed = hunks.to_vec();
    changed[0]
        .lines
        .push(HunkLine::Context("next_line_changed()".into()));
    changed[0].old_count += 1;
    changed[0].new_count += 1;
    let mut edited = analyzer.analyze_file(&changed).await.findings;
    apply_analyzed(&mut edited, &[changed], &store);
    assert_eq!(edited.len(), 2);
    assert_eq!(request_count(&server).await, 2);
    let mut removed = hunks.to_vec();
    removed[0].lines[0] = HunkLine::Removed("c".repeat(150_000));
    let mut edited = analyzer.analyze_file(&removed).await.findings;
    apply_analyzed(&mut edited, std::slice::from_ref(&removed), &store);
    assert_eq!(edited.len(), 2);
    assert_ne!(edited[0].fingerprint, first[0].fingerprint);
    assert_eq!(edited[1].fingerprint, first[1].fingerprint);
    let mut reused = first.clone();
    apply(&mut reused, &source, &store);
    assert_eq!(reused, first[1..]);
    let original = first.clone();
    let mut smaller = source.clone();
    smaller[0][0].lines.remove(1);
    smaller[0][0].old_count -= 1;
    apply(&mut first, &smaller, &store);
    assert_eq!(first, original);
    let mut ordinary = vec![first[0].clone()];
    ordinary[0].fingerprint = None;
    let changed = [removed];
    apply(&mut ordinary, &changed, &Store::default());
    store.insert(ordinary[0].fingerprint.clone().unwrap());
    apply(&mut first, &changed, &store);
    apply(&mut first, &changed, &store);
    assert_eq!(first, original);
    hunks[0].lines.pop();
    hunks[0].new_count = 0;
    let failed = analyzer.analyze_files_live(&[&hunks]).await;
    assert!(matches!(
        failed.failed_files.get(Path::new("delete.py")),
        Some(FailureReason::PayloadTooLarge { .. })
    ));
    assert_eq!(request_count(&server).await, 3);
}

#[test]
fn isolated_removals_keep_other_changes_packed_and_use_the_small_neighbor() {
    use crate::analysis::payload::chunks;
    let mut hunks = added_lines_hunk("mixed.py", 1);
    let mut lines = vec![
        HunkLine::Context("small".into()),
        HunkLine::Removed("x".repeat(250_000)),
        HunkLine::Context("y".repeat(20_000)),
    ];
    for _ in 0..5 {
        lines.push(HunkLine::Added("z".repeat(20_000)));
        lines.push(HunkLine::Context("blank".into()));
    }
    hunks[0].old_start = 1;
    hunks[0].old_count = 8;
    hunks[0].new_count = 12;
    hunks[0].lines = lines;
    let path = &hunks[0].file_path;
    let language = languages::detect(path).unwrap();
    let parts = chunks(language, &hunks);
    assert_eq!(parts.len(), 2);
    assert!(
        parts[0]
            .render(path, language)
            .contains("      1 | small\n-       | x")
    );
    assert_eq!(parts[1].valid_lines(), [3, 5, 7, 9, 11].into());
}

#[test]
fn removal_runs_keep_local_anchors_including_interior_context() {
    use crate::analysis::payload::chunks;
    let mut hunks = added_lines_hunk("delete.py", 1);
    hunks[0].lines = vec![
        HunkLine::Removed("a".repeat(100_000)),
        HunkLine::Context("middle".into()),
        HunkLine::Context("y".repeat(100_000)),
        HunkLine::Removed("b".repeat(100_000)),
    ];
    let mut other = hunks[0].clone();
    other.new_start = 200;
    other.lines = vec![
        HunkLine::Context("other".into()),
        HunkLine::Removed("c".into()),
    ];
    hunks.push(other);
    let path = &hunks[0].file_path;
    let language = languages::detect(path).unwrap();
    let parts = chunks(language, &hunks);
    assert_eq!(parts.len(), 1);
    let text = parts[0].render(path, language);
    assert!(text.contains("a\n      1 | middle\n-       | b"));
    assert!(text.ends_with("    200 | other\n-       | c\n"));
    assert!(text.contains("b\n\n--- Review removals"));
    assert_eq!(parts[0].valid_lines(), [1, 200].into());
}

#[test]
fn removal_fits_with_its_own_header_and_exactly_one_anchor() {
    use crate::analysis::payload::chunks;
    let mut hunks = added_lines_hunk("delete.py", 1);
    hunks[0].lines = vec![
        HunkLine::Removed("x".repeat(261_900)),
        HunkLine::Context("s".into()),
    ];
    let language = languages::detect(&hunks[0].file_path).unwrap();
    let parts = chunks(language, &hunks);
    assert_eq!(parts.len(), 1);
    let rendered = parts[0].render(&hunks[0].file_path, language);
    assert!(rendered.ends_with("      1 | s\n"));
    let exact = 261_900 + PAYLOAD_MAX_BYTES as usize - rendered.len();
    hunks[0].lines[0] = HunkLine::Removed("x".repeat(exact));
    assert_eq!(chunks(language, &hunks).len(), 1);
    hunks[0].lines[0] = HunkLine::Removed("x".repeat(exact + 1));
    assert!(chunks(language, &hunks).is_empty());
}

#[test]
fn many_short_removals_share_bounded_requests() {
    use crate::analysis::payload::chunks;
    let mut hunks = added_lines_hunk("delete.py", 1);
    hunks[0].lines = (0..2_000)
        .flat_map(|_| {
            [
                HunkLine::Removed("x".into()),
                HunkLine::Context("y".repeat(125)),
            ]
        })
        .collect();
    let path = &hunks[0].file_path;
    let language = languages::detect(path).unwrap();
    let parts = chunks(language, &hunks);
    assert_eq!(parts.len(), 2);
    let count = parts
        .iter()
        .map(|p| p.render(path, language).matches("-       | x\n").count())
        .sum::<usize>();
    assert_eq!(count, 2_000);
    assert_eq!(
        parts.iter().map(|p| p.valid_lines().len()).sum::<usize>(),
        2_000
    );
}

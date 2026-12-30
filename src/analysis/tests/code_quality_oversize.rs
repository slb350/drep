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
            let messages = body["messages"].as_array().unwrap();
            let text = messages.last().unwrap()["content"].as_str().unwrap();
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
    assert_eq!(parts[0].valid_lines(), [1].into());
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
    assert!(!pass.has_misses());
    assert_eq!(pass.result.failed_files, result.failed_files);
    assert_eq!(request_count(&server).await, 2);
}

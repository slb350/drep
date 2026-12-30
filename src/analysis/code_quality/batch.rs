//! Restore file boundaries, then admit one bounded request at a time.

use std::borrow::Cow;
use std::sync::Arc;

use futures::future::join_all;
use futures::stream::{self, StreamExt};

use super::{CodeQualityAnalyzer, Excerpt, FileReview, Review, analysis_prompt};
use crate::analysis::payload;
use crate::analysis::result::{AnalysisResult, FailureReason};
use crate::diff::hunks::{Hunk, group_by_file};
use crate::languages;

/// Keep the ordinary file's first rendering. Excerpts render lazily.
type Request<'a> = Result<(FileReview<'a>, Option<String>), AnalysisResult>;

fn requests(hunks: &[Hunk]) -> impl Iterator<Item = Request<'_>> {
    let language = hunks
        .first()
        .and_then(|first| languages::detect(&first.file_path));
    language.into_iter().flat_map(move |language| {
        let file = FileReview {
            hunks,
            language,
            chunk: None,
        };
        let mut chunks = Vec::new();
        let single = match file.render() {
            Ok(text) => Some(Ok((file, Some(text)))),
            Err(reason) => {
                chunks = payload::chunks(language, hunks);
                chunks
                    .is_empty()
                    .then(|| Err(AnalysisResult::failed(file.path().to_owned(), reason)))
            }
        };
        let mut providers = None;
        single
            .into_iter()
            .chain(chunks.into_iter().map(move |chunk| {
                Ok((
                    FileReview {
                        hunks,
                        language,
                        chunk: Some(Excerpt {
                            content: chunk,
                            providers: Arc::clone(providers.get_or_insert_with(Arc::default)),
                        }),
                    },
                    None,
                ))
            }))
    })
}

fn prepare(request: Request<'_>) -> Result<(FileReview<'_>, String), AnalysisResult> {
    let (file, text) = request?;
    let text = match text {
        Some(text) => text,
        None => file
            .render()
            .map_err(|reason| AnalysisResult::failed(file.path().to_owned(), reason))?,
    };
    Ok((file, text))
}

/// A cache miss identifies one immutable excerpt, even though failures and
/// review limits are reported once per file.
#[derive(Default)]
pub(crate) struct Preflight<'a> {
    pub(crate) result: AnalysisResult,
    misses: Vec<FileReview<'a>>,
}

impl Preflight<'_> {
    pub(crate) fn has_misses(&self) -> bool {
        !self.misses.is_empty()
    }

    pub(crate) async fn review(
        mut self,
        analyzer: &CodeQualityAnalyzer,
    ) -> (AnalysisResult, AnalysisResult) {
        self.result
            .failed_files
            .retain(|_, reason| !matches!(reason, FailureReason::CacheMiss));
        let live = analyzer
            .fresh(self.misses.into_iter().map(|file| Ok((file, None))))
            .await;
        (self.result, live)
    }
}

impl CodeQualityAnalyzer {
    /// CLI input has already been grouped by path. Preserve the exact misses
    /// until the caller can determine whether a live pass is allowed.
    pub(crate) async fn start<'a>(&self, groups: &'a [Vec<Hunk>]) -> Preflight<'a> {
        if self.cache_only {
            self.cached(groups.iter().map(Vec::as_slice))
        } else {
            Preflight {
                result: self.analyze_files(groups).await,
                misses: Vec::new(),
            }
        }
    }

    fn cached<'a>(&self, groups: impl Iterator<Item = &'a [Hunk]>) -> Preflight<'a> {
        let mut pass = Preflight::default();
        for request in groups.flat_map(requests) {
            match prepare(request) {
                Err(result) => pass.result.merge(result),
                Ok((file, text)) => {
                    let system = analysis_prompt(file.language);
                    if let Some(hit) =
                        self.chain
                            .cached_json_for(&system, &text, &self.cache, file.providers())
                    {
                        pass.result.merge(self.finish(&file, hit));
                    } else {
                        pass.misses.push(file);
                    }
                }
            }
        }
        // A bad cached answer outranks a miss on any sibling excerpt.
        for file in &pass.misses {
            pass.result
                .failed_files
                .entry(file.path().to_owned())
                .or_insert(FailureReason::CacheMiss);
        }
        pass
    }

    pub(super) async fn analyze_groups<'a>(
        &self,
        by_file: impl IntoIterator<Item = &'a [Hunk]>,
    ) -> AnalysisResult {
        let groups = partition_hunks(by_file);
        if self.cache_only {
            return self.cached(groups.iter().map(AsRef::as_ref)).result;
        }
        // A warm answer must not wait behind a queued request. Plan each
        // file inside its future so join_all never buffers all file texts.
        let reviews = groups.iter().map(|group| async {
            let mut parts = requests(group).map(|request| async move {
                match prepare(request) {
                    Err(result) => result,
                    Ok((file, text)) => self.review_file(&file, text, Review::PreferCache).await,
                }
            });
            let Some(first) = parts.next() else {
                return AnalysisResult::default();
            };
            let Some(second) = parts.next() else {
                return first.await;
            };
            let mut result = AnalysisResult::default();
            for part in join_all([first, second].into_iter().chain(parts)).await {
                result.merge(part);
            }
            result
        });
        let mut merged = AnalysisResult::default();
        for result in join_all(reviews).await {
            merged.merge(result);
        }
        merged
    }

    async fn prepare_fresh<'a>(
        &'a self,
        request: Request<'a>,
    ) -> Result<(FileReview<'a>, String, Review<'a>), AnalysisResult> {
        let (file, text) = prepare(request)?;
        let review = self.chain.admit_fresh().await;
        if matches!(review, Review::Admitted(_)) {
            Ok((file, text, review))
        } else {
            Err(self.review_file(&file, text, review).await)
        }
    }

    pub(super) async fn analyze_fresh_groups(&self, by_file: &[&[Hunk]]) -> AnalysisResult {
        let groups = partition_hunks(by_file.iter().copied());
        self.fresh(groups.iter().flat_map(|group| requests(group)))
            .await
    }

    async fn fresh<'a>(&'a self, requests: impl Iterator<Item = Request<'a>>) -> AnalysisResult {
        // `then` admits one request at a time. Only admitted work runs
        // concurrently, with provider permits bounding actual concurrency.
        let mut slots = Vec::new();
        let completed = stream::iter(requests)
            .then(|request| self.prepare_fresh(request))
            .filter_map(|admitted| {
                let index = slots.len();
                let task = match admitted {
                    Ok((file, text, review)) => {
                        slots.push(AnalysisResult::default());
                        Some(async move { (index, self.review_file(&file, text, review).await) })
                    }
                    Err(result) => {
                        slots.push(result);
                        None
                    }
                };
                futures::future::ready(task)
            })
            .buffer_unordered(usize::MAX)
            .collect::<Vec<_>>()
            .await;
        for (index, result) in completed {
            slots[index] = result;
        }
        let mut merged = AnalysisResult::default();
        for result in slots {
            merged.merge(result);
        }
        merged
    }
}

/// Borrow each correctly grouped slice. Only a public caller mixing files
/// in one slice needs an owned copy to restore the per-path boundary.
fn partition_hunks<'a>(by_file: impl IntoIterator<Item = &'a [Hunk]>) -> Vec<Cow<'a, [Hunk]>> {
    let by_file = by_file.into_iter();
    let mut groups = Vec::with_capacity(by_file.size_hint().0);
    for hunks in by_file {
        if let Some((first, rest)) = hunks.split_first()
            && rest.iter().any(|hunk| hunk.file_path != first.file_path)
        {
            groups.extend(
                group_by_file(hunks.iter().cloned())
                    .into_iter()
                    .map(Cow::Owned),
            );
        } else {
            groups.push(Cow::Borrowed(hunks));
        }
    }
    groups
}

#[cfg(test)]
mod tests {
    use super::{Cow, partition_hunks};
    use crate::diff::hunks::Hunk;
    use std::path::PathBuf;

    #[test]
    fn already_grouped_hunks_remain_borrowed() {
        let hunks = [Hunk::whole_file(PathBuf::from("same.rs"), "one\ntwo\n")];
        let groups = partition_hunks([hunks.as_slice()]);
        let [Cow::Borrowed(group)] = groups.as_slice() else {
            panic!("an already-grouped slice must stay on the zero-copy path");
        };
        assert!(std::ptr::eq(group.as_ptr(), hunks.as_ptr()));
    }

    #[tokio::test]
    async fn terminal_demotion_finishes_in_the_producer() {
        use crate::analysis::tests::support::analyzer_for;
        use crate::test_support::{request_count, server_failing_with};
        let server = server_failing_with(401).await;
        let (analyzer, _dir) = analyzer_for(&server);
        let group = [Hunk::whole_file(PathBuf::from("one.py"), "x = 1\n")];
        let failed = analyzer.analyze_files_live(&[&group]).await;
        assert!(analyzer.chain().providers()[0].is_down());
        let Err(local) = analyzer
            .prepare_fresh(super::requests(&group).next().unwrap())
            .await
        else {
            panic!("a demoted chain queued a rendered prompt without a permit");
        };
        assert_eq!(local.failed_files, failed.failed_files);
        assert_eq!(request_count(&server).await, 1);
    }
}

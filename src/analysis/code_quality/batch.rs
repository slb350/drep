//! Restore file boundaries and schedule one analysis per file.

use std::borrow::Cow;

use futures::future::join_all;
use futures::stream::{self, StreamExt};

use super::{CodeQualityAnalyzer, FileReview, Review};
use crate::analysis::result::AnalysisResult;
use crate::diff::hunks::{Hunk, group_by_file};

impl CodeQualityAnalyzer {
    pub(super) async fn analyze_groups<'a>(
        &self,
        by_file: impl IntoIterator<Item = &'a [Hunk]>,
    ) -> AnalysisResult {
        let groups = partition_hunks(by_file);
        let mut merged = AnalysisResult::default();
        let reviews = groups.iter().map(|group| async {
            match FileReview::prepare(group) {
                Err(result) => result,
                Ok(file) => {
                    self.review_file(file, (!self.cache_only).then_some(Review::PreferCache))
                        .await
                }
            }
        });
        if self.cache_only {
            for review in reviews {
                merged.merge(review.await);
            }
        } else {
            // A warm answer must not wait behind a queued request.
            for result in join_all(reviews).await {
                merged.merge(result);
            }
        }
        merged
    }

    /// Finish local outcomes in the producer. Only files with an active
    /// provider permit belong in the concurrent queue.
    async fn prepare_fresh<'a>(
        &'a self,
        group: &'a [Hunk],
    ) -> Result<(FileReview<'a>, Review<'a>), AnalysisResult> {
        let file = FileReview::prepare(group)?;
        let review = self.chain.admit_fresh().await;
        if matches!(review, Review::Admitted(_)) {
            Ok((file, review))
        } else {
            // Replay the terminal failure in order without queueing another
            // rendered prompt behind earlier completions.
            Err(self.review_file(file, Some(review)).await)
        }
    }

    pub(super) async fn analyze_fresh_groups(&self, by_file: &[&[Hunk]]) -> AnalysisResult {
        let groups = partition_hunks(by_file.iter().copied());
        let mut results = Vec::with_capacity(groups.len());
        results.resize_with(groups.len(), AnalysisResult::default);
        // Only the next file waits to enter the chain. Once admitted it
        // can move to a fallback without occupying a slot on the primary.
        stream::iter(groups.iter().zip(&mut results))
            .filter_map(|(group, slot)| async move {
                match self.prepare_fresh(group).await {
                    Ok((file, review)) => Some((file, slot, review)),
                    Err(result) => {
                        *slot = result;
                        None
                    }
                }
            })
            .for_each_concurrent(None, |(file, slot, review)| async move {
                *slot = self.review_file(file, Some(review)).await;
            })
            .await;
        let mut merged = AnalysisResult::default();
        for result in results {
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
        let Err(local) = analyzer.prepare_fresh(&group).await else {
            panic!("a demoted chain queued a rendered prompt without a permit");
        };
        assert_eq!(local.failed_files, failed.failed_files);
        assert_eq!(request_count(&server).await, 1);
    }
}

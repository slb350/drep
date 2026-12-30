//! Persistent, source-sensitive acknowledgement of rejected LLM findings.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use anyhow::{Context, Result, anyhow};
use serde::{Deserialize, Serialize};

use crate::analysis::findings::Finding;
use crate::atomic_file::{self, Mode};
use crate::diff::hunks::{Hunk, HunkLine};

pub const DEFAULT_PATH: &str = ".drep/acknowledgements.toml";
/// The directory component of [`DEFAULT_PATH`].
const DIRECTORY: &str = ".drep";
const CONTEXT_RADIUS: u32 = 3;
/// How much of a toml parse message reaches the terminal.
const PARSE_MESSAGE_MAX: usize = 200;

#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Store {
    #[serde(default)]
    fingerprints: BTreeSet<String>,
}

impl Store {
    /// Read the store under `root`; an absent store is an empty one.
    ///
    /// The store is repository content, so a branch under review chooses what
    /// sits at this path. Neither the directory nor the file may be a symbolic
    /// link, or reading would open any file on the reviewer's machine. A parse
    /// failure reports the toml message alone, excerpted: the error's
    /// `Display` renders the offending source line, and the message can quote
    /// a key holding control characters.
    pub fn load(root: &Path) -> Result<Self> {
        let path = root.join(DEFAULT_PATH);
        refuse_link(&root.join(DIRECTORY))?;
        refuse_link(&path)?;
        let raw = match std::fs::read_to_string(&path) {
            Ok(raw) => raw,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(err) => {
                return Err(err).with_context(|| format!("could not read {}", path.display()));
            }
        };
        toml::from_str(&raw).map_err(|err: toml::de::Error| {
            anyhow!(
                "could not parse {}: {}",
                path.display(),
                crate::text::excerpt(err.message(), PARSE_MESSAGE_MAX)
            )
        })
    }

    pub fn contains(&self, fingerprint: &str) -> bool {
        self.fingerprints.contains(fingerprint)
    }

    pub fn insert(&mut self, fingerprint: String) -> bool {
        self.fingerprints.insert(fingerprint)
    }

    pub fn save(&self, root: &Path) -> Result<()> {
        let path = root.join(DEFAULT_PATH);
        let parent = path
            .parent()
            .ok_or_else(|| anyhow!("{} has no parent", path.display()))?;
        // Checked before creation: a linked directory would receive the
        // temporary and the published store outside the repository. The file
        // itself needs no check, because `persist` replaces a link rather
        // than writing through it.
        refuse_link(parent)?;
        std::fs::create_dir_all(parent)
            .with_context(|| format!("could not create {}", parent.display()))?;
        let rendered = toml::to_string_pretty(self).context("could not render acknowledgements")?;
        atomic_file::publish(&path, rendered.as_bytes(), Mode::Replace)
            .with_context(|| format!("could not publish {}", path.display()))?;
        Ok(())
    }
}

/// Refuse a symbolic link at `path`.
///
/// An absent or uninspectable path passes: the read or directory creation that
/// follows meets the same condition and reports it.
fn refuse_link(path: &Path) -> Result<()> {
    if std::fs::symlink_metadata(path).is_ok_and(|metadata| metadata.file_type().is_symlink()) {
        return Err(anyhow!(
            "{} is a symbolic link; acknowledgements are read and written only inside the \
             repository",
            path.display()
        ));
    }
    Ok(())
}

pub fn validate_fingerprint(value: &str) -> Result<()> {
    if value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        Ok(())
    } else {
        Err(anyhow!(
            "invalid finding fingerprint `{value}`; expected 64 lowercase hexadecimal characters"
        ))
    }
}

/// Several removal-only requests can cite the same surviving line. Include
/// the reviewed removals and their anchor before merging the parts, without
/// tying acknowledgements to absolute line numbers or model wording.
pub(super) fn identify_removals(
    findings: &mut [Finding],
    hunks: &[Hunk],
    part: &super::payload::Chunk<'_>,
) {
    let mut index = BTreeMap::new();
    index_part(&mut index, part);
    for finding in findings {
        if let Some(digest) = index.get(&finding.line).and_then(|entries| entries.first()) {
            finding.fingerprint =
                fingerprint(finding, hunks).map(|nearby| removal_key(&nearby, digest));
        }
    }
}

fn index_part(index: &mut BTreeMap<u32, Vec<blake3::Hash>>, part: &super::payload::Chunk<'_>) {
    for block in part.removal_blocks() {
        let digest = removal_digest(block.iter().map(|(_, line)| *line));
        for line in block.iter().filter_map(|(n, _)| *n) {
            index.entry(line).or_default().push(digest);
        }
    }
}

fn removal_digest<'a>(lines: impl Iterator<Item = &'a HunkLine>) -> blake3::Hash {
    let mut source = blake3::Hasher::new();
    source.update(b"drep-removals-v1\0");
    for line in lines {
        source.update(&[line.marker() as u8]);
        source.update(line.content().as_bytes());
        source.update(b"\n");
    }
    source.finalize()
}

fn removal_key(nearby: &str, digest: &blake3::Hash) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(nearby.as_bytes());
    hasher.update(digest.as_bytes());
    hasher.finalize().to_hex().to_string()
}

/// Revalidate findings against the supplied source. Unmatched findings
/// retain their original identity and stay visible until reanalysis.
/// For results just produced by the analyzer use [`apply_analyzed`].
pub fn apply(findings: &mut Vec<Finding>, by_file: &[Vec<Hunk>], store: &Store) {
    apply_with(findings, by_file, store, false);
}

/// Apply acknowledgements to fresh analyzer output for these exact hunks.
/// It trusts the removal fingerprints computed before merging excerpts.
/// For reused or edited findings use [`apply`].
pub fn apply_analyzed(findings: &mut Vec<Finding>, by_file: &[Vec<Hunk>], store: &Store) {
    apply_with(findings, by_file, store, true);
}

fn apply_with(findings: &mut Vec<Finding>, by_file: &[Vec<Hunk>], store: &Store, fresh: bool) {
    if findings.is_empty() {
        return;
    }
    let hunks_by_file: BTreeMap<_, _> = by_file
        .iter()
        .filter_map(|hunks| {
            let path = hunks.first()?.file_path.as_path();
            Some((path, (hunks.as_slice(), OnceCell::new())))
        })
        .collect();
    findings.retain_mut(|finding| {
        let Some((hunks, removals)) = hunks_by_file.get(Path::new(&finding.file_path)) else {
            return true;
        };
        let Some(prior) = &finding.fingerprint else {
            finding.fingerprint = fingerprint(finding, hunks);
            return finding
                .fingerprint
                .as_deref()
                .is_none_or(|key| !store.contains(key));
        };
        if !store.contains(prior) {
            return true;
        }
        if fresh {
            return false;
        }
        let Some(nearby) = fingerprint(finding, hunks) else {
            return true;
        };
        if *prior == nearby {
            return false;
        }
        // A stale key must never be replaced with the generic location key.
        // Otherwise applying the same store twice could hide the finding.
        removals
            .get_or_init(|| removal_index(hunks))
            .get(&finding.line)
            .is_none_or(|digests| {
                digests
                    .iter()
                    .all(|digest| removal_key(&nearby, digest) != *prior)
            })
    });
}

/// Only replan when rechecking saved findings. Use the same overflow
/// boundary as live review, and hash each removal excerpt once per file.
fn removal_index(hunks: &[Hunk]) -> BTreeMap<u32, Vec<blake3::Hash>> {
    use super::payload::{PAYLOAD_MAX_BYTES, RenderOutcome, chunks, render_within};
    let mut index = BTreeMap::<u32, Vec<blake3::Hash>>::new();
    if let Some(language) = crate::languages::detect(&hunks[0].file_path)
        && let Some(RenderOutcome::TooLarge { .. }) =
            render_within(language, hunks, PAYLOAD_MAX_BYTES)
    {
        for part in chunks(language, hunks) {
            index_part(&mut index, &part);
        }
    }
    index
}

fn fingerprint(finding: &Finding, hunks: &[Hunk]) -> Option<String> {
    let start = finding.line.saturating_sub(CONTEXT_RADIUS);
    let end = finding.line.saturating_add(CONTEXT_RADIUS);
    let mut hasher = blake3::Hasher::new();
    hasher.update(b"drep-acknowledgement-v1\0");
    hasher.update(finding.file_path.as_bytes());
    hasher.update(b"\0");
    hasher.update(finding.kind.as_bytes());
    let mut contains_target = false;
    for (number, content) in hunks.iter().flat_map(Hunk::numbered_new_lines) {
        let is_target = number == finding.line;
        if is_target {
            contains_target = true;
        }
        if (start..=end).contains(&number) {
            hasher.update(b"\0");
            hasher.update(if is_target { b"target\0" } else { b"context\0" });
            hasher.update(content.as_bytes());
        }
    }
    contains_target.then(|| hasher.finalize().to_hex().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::findings::Severity;
    use std::path::PathBuf;

    fn finding(line: u32) -> Finding {
        Finding {
            kind: "bug".to_owned(),
            severity: Severity::Error,
            file_path: "src/lib.rs".to_owned(),
            line,
            column: None,
            message: "message".to_owned(),
            suggestion: None,
            asserts_compile_failure: false,
            fingerprint: None,
        }
    }

    #[test]
    fn fingerprint_survives_line_movement_but_expires_on_source_change() {
        let original = Hunk::whole_file(
            PathBuf::from("src/lib.rs"),
            "zero\na\nb\nc\ntarget\nd\ne\nf\ntail\n",
        );
        let shifted = Hunk::whole_file(
            PathBuf::from("src/lib.rs"),
            "extra\nzero\na\nb\nc\ntarget\nd\ne\nf\ntail\n",
        );
        let changed = Hunk::whole_file(
            PathBuf::from("src/lib.rs"),
            "zero\na\nb\nc\ntarget changed\nd\ne\nf\ntail\n",
        );
        let first = fingerprint(&finding(5), &[original]).expect("first fingerprint");
        assert_eq!(first, fingerprint(&finding(6), &[shifted]).unwrap());
        assert_ne!(first, fingerprint(&finding(5), &[changed]).unwrap());
    }

    #[test]
    fn store_round_trips_atomically() {
        let dir = tempfile::tempdir().expect("tempdir");
        let mut store = Store::default();
        let key = "a".repeat(64);
        assert!(store.insert(key.clone()));
        store.save(dir.path()).expect("save");
        assert!(Store::load(dir.path()).expect("load").contains(&key));
    }

    #[test]
    fn a_store_read_error_is_not_treated_as_an_absent_store() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join(DEFAULT_PATH);
        std::fs::create_dir_all(&path).expect("directory in place of store file");

        let err = Store::load(dir.path()).expect_err("a present unreadable store must fail");

        assert!(
            err.to_string().contains("could not read"),
            "the error should identify the failed read: {err:#}"
        );
    }

    #[cfg(unix)]
    #[test]
    fn a_store_linked_out_of_the_repository_is_neither_read_nor_quoted() {
        // The store is repository content, so a branch under review can make
        // it a link to any file on the reviewer's machine. Reading through it
        // and reporting the parse error rendered the target's first line.
        let outside = tempfile::tempdir().expect("outside dir");
        let secret = outside.path().join("netrc");
        std::fs::write(&secret, "machine example.com password hunter2-secret\n")
            .expect("outside file");
        let repo = tempfile::tempdir().expect("repo");
        std::fs::create_dir(repo.path().join(".drep")).expect(".drep");
        std::os::unix::fs::symlink(&secret, repo.path().join(DEFAULT_PATH)).expect("symlink");

        let err = Store::load(repo.path()).expect_err("a linked store must be refused");
        let rendered = format!("{err:#} {err:?}");

        assert!(
            !rendered.contains("hunter2-secret"),
            "the error quoted a file outside the repository: {rendered}"
        );
        assert!(rendered.contains("is a symbolic link"), "{rendered}");
    }

    #[cfg(unix)]
    #[test]
    fn a_store_inside_a_linked_directory_is_not_read() {
        // The file is regular, so only the directory check can refuse it.
        let outside = tempfile::tempdir().expect("outside dir");
        let mut store = Store::default();
        store.insert("a".repeat(64));
        store.save(outside.path()).expect("outside store");
        let repo = tempfile::tempdir().expect("repo");
        std::os::unix::fs::symlink(outside.path().join(".drep"), repo.path().join(".drep"))
            .expect("symlink");

        let err = Store::load(repo.path()).expect_err("a linked directory must be refused");

        assert!(format!("{err:#}").contains("is a symbolic link"), "{err:#}");
    }

    #[test]
    fn a_parse_error_quotes_neither_the_source_line_nor_its_control_characters() {
        let repo = tempfile::tempdir().expect("repo");
        let path = repo.path().join(DEFAULT_PATH);
        std::fs::create_dir_all(path.parent().expect("parent")).expect(".drep");
        std::fs::write(
            &path,
            "\"\\u001b]52;c;Zm9v\\u0007\" = \"source-line-text\"\n",
        )
        .expect("store");

        let err = Store::load(repo.path()).expect_err("an unknown field is a parse error");
        let rendered = format!("{err:#}");

        assert!(rendered.contains("unknown field"), "{rendered}");
        assert!(!rendered.contains("source-line-text"), "{rendered}");
        assert!(!rendered.chars().any(char::is_control), "{rendered:?}");
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_store_directory_is_never_written_through() {
        let outside = tempfile::tempdir().expect("outside dir");
        let repo = tempfile::tempdir().expect("repo");
        std::os::unix::fs::symlink(outside.path(), repo.path().join(".drep")).expect("symlink");
        let mut store = Store::default();
        store.insert("a".repeat(64));

        let err = store
            .save(repo.path())
            .expect_err("a linked directory must be refused");

        assert!(format!("{err:#}").contains("is a symbolic link"), "{err:#}");
        assert!(
            std::fs::read_dir(outside.path())
                .expect("outside dir")
                .next()
                .is_none(),
            "save wrote into a directory outside the repository"
        );
    }

    #[test]
    fn applying_a_recorded_fingerprint_suppresses_the_same_source_context() {
        let hunks = vec![vec![Hunk::whole_file(
            PathBuf::from("src/lib.rs"),
            "one\ntarget\nthree\n",
        )]];
        let mut first = vec![finding(2)];
        apply(&mut first, &hunks, &Store::default());
        let key = first[0].fingerprint.clone().expect("fingerprint");

        let mut store = Store::default();
        store.insert(key);
        let mut repeated = vec![finding(2)];
        apply(&mut repeated, &hunks, &store);

        assert!(repeated.is_empty());
        let changed = vec![vec![Hunk::whole_file(
            PathBuf::from("src/lib.rs"),
            "new\ntarget\nthree\n",
        )]];
        apply(&mut first, &changed, &store);
        assert_eq!(first.len(), 1);
        assert!(store.contains(first[0].fingerprint.as_deref().unwrap()));
    }

    #[test]
    fn two_findings_in_the_same_context_have_distinct_fingerprints() {
        let hunk = Hunk::whole_file(PathBuf::from("src/lib.rs"), "one\ntwo\nthree\n");
        assert_ne!(
            fingerprint(&finding(1), std::slice::from_ref(&hunk)),
            fingerprint(&finding(2), std::slice::from_ref(&hunk))
        );
    }
}

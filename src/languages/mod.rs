//! Language registry: resolve a `Path` to the language that owns its extension.

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::sync::LazyLock;

pub mod definitions;
pub mod runner;
pub mod spec;

// One public path per type, matching `analysis`: no facade re-exports, so
// consumers cannot drift between `languages::ToolSpec` and
// `languages::spec::ToolSpec`.
use spec::LanguageSupport;

/// The language owning `path`, or `None` if drep does not analyze it.
///
/// Case-insensitive, matching the rest of drep's file-target policy.
pub fn detect(path: &Path) -> Option<&'static LanguageSupport> {
    detect_index(path).map(|index| all_languages()[index])
}

/// Whether `left` and `right` are owned by the same language, or both by none.
///
/// The question a moved file raises: content reviewed as Python under one name
/// has not been reviewed as the shell script it becomes under another.
pub(crate) fn same_language(left: &Path, right: &Path) -> bool {
    detect_index(left) == detect_index(right)
}

/// The index of the language owning `path` within [`all_languages`].
///
/// The index *is* the language's identity, which is what [`group_by_language`]
/// needs; recovering it afterwards by comparing pointers meant scanning the
/// table twice for an answer the first scan already had.
fn detect_index(path: &Path) -> Option<usize> {
    // Extension first, whole name second, and never the other way round: a
    // name match must not shadow a language that claims the suffix, or a file
    // called `Dockerfile.ts` would stop being TypeScript.
    //
    // Both lookups classify the name with its padding removed, for the reason
    // [`without_name_padding`] states. The stem rule alone keeps the name as
    // spelled: its variant is a free-form suffix, and re-reading it against a
    // trimmed name would change which names it claims (`Dockerfile. ` is a
    // non-empty variant today) rather than only add tolerance.
    if let Some(ext) = extension(path)
        && let Some(index) = by_extension(ext)
    {
        return (!definitions::is_generated(all_languages()[index], path)).then_some(index);
    }
    let name = path.file_name()?.to_str()?;
    by_filename(without_name_padding(name)).or_else(|| by_filename_stem(name))
}

/// `name` with the bytes that carry no file-type information removed: ASCII
/// whitespace and ASCII control characters around it.
///
/// A name under review is chosen by the commit being reviewed, and git hands
/// drep its bytes back exactly as they were spelled - a trailing space
/// *unquoted*, because git's quoting table never quotes the space, and every
/// other padding byte quoted and reversed by `diff::quoting::decode`. So
/// `evil.py ` and `Dockerfile\u{b}` reach classification as the registered
/// `evil.py` and `Dockerfile` wearing attacker-chosen padding, and keeping the
/// padding there (`Path::extension` answers `"py "`) drops the file from every
/// review mode with no hunk and no failure - the silent pass this registry
/// exists to refuse. Padding is not spelling, exactly as case is not: the same
/// tolerance the registry already extends to case.
fn without_name_padding(name: &str) -> &str {
    name.trim_matches(|character: char| character == ' ' || character.is_ascii_control())
}

/// Source classification, Markdown, and configuration globs all accept
/// the same padding around a UTF-8 extension.
fn extension(path: &Path) -> Option<&str> {
    path.extension()?.to_str().map(without_name_padding)
}

pub(crate) fn matches_extension(path: &Path, expected: &str) -> bool {
    extension(path).is_some_and(|ext| ext.eq_ignore_ascii_case(expected))
}

/// Precomputed O(1) lookup tables over [`all_languages`].
struct RegistryIndex {
    /// Bare lower-case extension (no leading dot) -> first owning language index.
    extensions: HashMap<&'static str, usize>,
    /// Length of the longest registered extension (without dot), so longer inputs
    /// reject without copying into the stack fold buffer.
    max_ext_len: usize,
    /// Compact list of `(exact_filename, language_index)` claims.
    filenames: Vec<(&'static str, usize)>,
    /// Compact list of `(stem_prefix, language_index)` claims.
    filename_prefixes: Vec<(&'static str, usize)>,
}

const MAX_STACK_EXT_BYTES: usize = 32;

static REGISTRY_INDEX: LazyLock<RegistryIndex> = LazyLock::new(|| {
    let mut extensions = HashMap::new();
    let mut max_ext_len = 0usize;
    let mut filenames = Vec::new();
    let mut filename_prefixes = Vec::new();
    for (index, lang) in all_languages().iter().enumerate() {
        for ext in lang.extensions {
            let bare = &ext[1..];
            max_ext_len = max_ext_len.max(bare.len());
            extensions.entry(bare).or_insert(index);
        }
        for name in lang.filenames {
            filenames.push((*name, index));
        }
        for prefix in lang.filename_prefixes {
            filename_prefixes.push((*prefix, index));
        }
    }
    debug_assert!(
        max_ext_len <= MAX_STACK_EXT_BYTES,
        "registered extension exceeds stack buffer"
    );
    RegistryIndex {
        extensions,
        max_ext_len,
        filenames,
        filename_prefixes,
    }
});

/// The language claiming `ext`, which carries no leading dot.
///
/// Zero heap allocation: ASCII case folding happens in a small stack buffer
/// before querying [`REGISTRY_INDEX`], keeping file-walk classification O(1).
fn by_extension(ext: &str) -> Option<usize> {
    let index = &*REGISTRY_INDEX;
    let bytes = ext.as_bytes();
    if bytes.len() > index.max_ext_len {
        return None;
    }
    let mut folded = [0u8; MAX_STACK_EXT_BYTES];
    for (dst, &src) in folded[..bytes.len()].iter_mut().zip(bytes) {
        *dst = src.to_ascii_lowercase();
    }
    let key = std::str::from_utf8(&folded[..bytes.len()]).ok()?;
    index.extensions.get(key).copied()
}

/// The language claiming the whole file name `name`.
///
/// `Path::extension` answers `None` for `Dockerfile`, `Makefile`, `Gemfile`
/// and `Jenkinsfile`, so without this they are dropped at language grouping
/// and reported as a clean run - the silent pass drep exists to refuse.
/// Case-insensitive, matching the extension lookup and the rest of drep's
/// file-target policy.
fn by_filename(name: &str) -> Option<usize> {
    REGISTRY_INDEX
        .filenames
        .iter()
        .find(|(known, _)| known.eq_ignore_ascii_case(name))
        .map(|(_, index)| *index)
}

/// The language claiming `name` as a dotted variant of a claimed stem, e.g.
/// `Dockerfile.dev`.
///
/// Exact whole-name claims cover the canonical file; this covers the
/// unbounded family of per-environment variants multi-image layouts produce.
/// Runs after the exact lookup, and the extension lookup runs before both,
/// so `Dockerfile.ts` stays TypeScript. The variant must carry a non-empty
/// suffix after the dot: `Dockerfile.` itself is claimed by neither rule.
fn by_filename_stem(name: &str) -> Option<usize> {
    // Split once, rather than re-slicing `name` per registered stem. Every
    // stem is dot-free ASCII, asserted by
    // `every_registered_entry_is_well_formed`, so the text before the first
    // dot is the only thing any of them can match.
    let (head, variant) = name.split_once('.')?;
    if variant.is_empty() {
        return None;
    }
    REGISTRY_INDEX
        .filename_prefixes
        .iter()
        .find(|(stem, _)| stem.eq_ignore_ascii_case(head))
        .map(|(_, index)| *index)
}

/// Bucket `paths` by the language that owns them.
///
/// The single answer to "which languages are present here, and with which
/// files". Both `drep check`'s deterministic layer (which needs the batch per
/// tool) and `drep doctor` (which needs the counts) ask it, so neither
/// re-derives language identity from a path — and neither can disagree with
/// the other about what this repository contains, which is the specific thing
/// `doctor` exists to report truthfully.
///
/// Paths that no registered language claims are dropped: drep has no opinion
/// on a file type it does not analyze. The result is ordered by
/// registration order rather than by name, so output is
/// stable across runs and reads in the order the language table is written.
///
/// Borrows rather than owns. The caller already holds the paths, and every
/// consumer converts them again for its own use - to argv strings in the tool
/// runner, to counts in `doctor` - so cloning into the buckets was a copy that
/// nothing read.
pub fn group_by_language<'a>(paths: &[&'a Path]) -> Vec<(&'static LanguageSupport, Vec<&'a Path>)> {
    let mut buckets: Vec<Vec<&'a Path>> = vec![Vec::new(); all_languages().len()];
    for path in paths {
        if let Some(index) = detect_index(path) {
            buckets[index].push(path);
        }
    }
    buckets
        .into_iter()
        .enumerate()
        .filter(|(_, files)| !files.is_empty())
        .map(|(index, files)| (all_languages()[index], files))
        .collect()
}

/// Every registered language, in registration order.
pub fn all_languages() -> &'static [&'static LanguageSupport] {
    &definitions::ALL_LANGUAGES[..]
}

/// Every extension any registered language claims, lowercased, with the dot.
///
/// Derived from the registry so adding a language automatically widens the
/// scan target set. Duplicates collapse: JavaScript and TypeScript both own
/// `.ts`-adjacent extensions, so a hand-written list here would silently need
/// to track them.
pub fn source_extensions() -> &'static [&'static str] {
    &SOURCE_EXTENSIONS
}

/// Computed once so repeated registry introspection does not rebuild a set
/// whose answer is fixed at compile time.
static SOURCE_EXTENSIONS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for lang in all_languages() {
        for ext in lang.extensions {
            if seen.insert(*ext) {
                out.push(*ext);
            }
        }
    }
    out
});

/// Every dependency/build directory any registered language creates.
///
/// Same deduplication discipline as `source_extensions`: each `LanguageSupport`
/// declares its own vendored directories, and the set is built once.
pub fn vendored_dirs() -> &'static [&'static str] {
    &VENDORED_DIRS
}

/// Computed once, for the same reason as [`SOURCE_EXTENSIONS`].
static VENDORED_DIRS: LazyLock<Vec<&'static str>> = LazyLock::new(|| {
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    for lang in all_languages() {
        for dir in lang.vendored_dirs {
            if seen.insert(*dir) {
                out.push(*dir);
            }
        }
    }
    out
});

#[cfg(test)]
mod tests;

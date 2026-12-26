//! `staged_contents`: each staged file with the content the commit records, read from the index.

use std::fs;
use std::path::PathBuf;

use crate::diff::staged_contents;
use crate::files;

use super::support::{GitRepo, RELATIVE, run_in};

#[tokio::test]
async fn the_content_is_the_indexs_exactly_whatever_the_working_tree_holds() {
    let repo = GitRepo::init().await;
    let root = repo.root();
    let staged = "# Staged\n\nThe commit records this.\n\n";
    fs::write(root.join("guide.md"), staged).expect("write");
    fs::write(root.join("main.rs"), "fn main() {}\n").expect("write");
    run_in(root, &["add", "guide.md", "main.rs"]).await;
    fs::write(root.join("guide.md"), "# Working tree\n").expect("rewrite");

    let contents = staged_contents(root, files::is_markdown)
        .await
        .expect("staged_contents");

    assert_eq!(contents.len(), 1, "{contents:?}");
    let (path, content) = &contents[0];
    assert_eq!(path, &PathBuf::from("guide.md"));
    assert_eq!(content.as_deref().expect("readable"), staged);
}

#[tokio::test]
async fn from_a_subdirectory_each_file_is_read_from_the_index_and_named_from_there() {
    for relative in RELATIVE {
        let repo = GitRepo::init().await;
        let root = repo.root();
        fs::create_dir(root.join("sub")).expect("subdirectory");
        fs::write(root.join("guide.md"), "# Top\n").expect("write");
        fs::write(root.join("sub").join("guide.md"), "# Sub\n").expect("write");
        run_in(root, &["add", "guide.md", "sub/guide.md"]).await;
        run_in(root, &["config", "--local", "diff.relative", relative]).await;

        let contents = staged_contents(&root.join("sub"), files::is_markdown)
            .await
            .expect("staged_contents");

        let read: Vec<_> = contents
            .iter()
            .map(|(path, content)| (path.clone(), content.as_deref().expect("readable")))
            .collect();
        assert_eq!(
            read,
            [
                (PathBuf::from("../guide.md"), "# Top\n"),
                (PathBuf::from("guide.md"), "# Sub\n"),
            ],
            "diff.relative={relative}"
        );
    }
}

/// A staged name that is not UTF-8 is read from the index by its bytes. It is staged straight into the index, since APFS refuses such a name on disk.
#[cfg(unix)]
#[tokio::test]
async fn a_name_that_is_not_utf8_is_read_by_its_bytes() {
    use std::ffi::{OsStr, OsString};
    use std::os::unix::ffi::OsStrExt;

    let repo = GitRepo::init().await;
    let root = repo.root();
    fs::write(root.join("plain.md"), "# Café\n").expect("write");
    let blob = crate::test_support::git_output(root, &["hash-object", "-w", "plain.md"]);
    let name = OsStr::from_bytes(b"caf\xe9.md");
    let mut cacheinfo = OsString::from(format!("100644,{blob},"));
    cacheinfo.push(name);
    run_in(
        root,
        &[
            OsStr::new("update-index"),
            OsStr::new("--add"),
            OsStr::new("--cacheinfo"),
            &cacheinfo,
        ],
    )
    .await;

    let contents = staged_contents(root, files::is_markdown)
        .await
        .expect("staged_contents");

    assert_eq!(contents.len(), 1, "{contents:?}");
    let (path, content) = &contents[0];
    assert_eq!(path, &PathBuf::from(name));
    assert_eq!(content.as_deref().expect("readable"), "# Café\n");
}

/// A staged name that begins with a stage number and a colon is read as itself.
///
/// Git reads `:<n>:<path>` as the index entry for `<path>` at merge stage `n`,
/// so a bare `:0:guide.md` spec names the clean `guide.md` in place of the
/// staged `0:guide.md`, and `:1:guide.md` names a conflict stage that does not
/// exist.
#[cfg(unix)]
#[tokio::test]
async fn a_name_that_looks_like_a_stage_number_is_read_as_itself() {
    let repo = GitRepo::init().await;
    let root = repo.root();
    fs::write(root.join("guide.md"), "# Clean\n").expect("write");
    fs::write(root.join("0:guide.md"), "# Zero\n\n```\n").expect("write");
    fs::write(root.join("1:guide.md"), "# One\n").expect("write");
    run_in(root, &["add", "--", "guide.md", "0:guide.md", "1:guide.md"]).await;

    let contents = staged_contents(root, files::is_markdown)
        .await
        .expect("staged_contents");

    let read: Vec<_> = contents
        .iter()
        .map(|(path, content)| {
            (
                path.clone(),
                content.as_deref().map_err(|err| err.to_string()),
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            (PathBuf::from("0:guide.md"), Ok("# Zero\n\n```\n")),
            (PathBuf::from("1:guide.md"), Ok("# One\n")),
            (PathBuf::from("guide.md"), Ok("# Clean\n")),
        ]
    );
}

/// A staged markdown name that begins with a space is read as itself, not as
/// its unspelled neighbour.
///
/// The `--name-only` listing prints a leading space unquoted, and the query
/// read it through `spawn_git`, which trims its whole output - so ` doc.md`
/// staged beside `doc.md` arrived as two `doc.md` lines, and both reads
/// fetched the benign `doc.md` while the attacker's document was never
/// analyzed. The commit gate then reported the run clean.
#[cfg(unix)]
#[tokio::test]
async fn a_name_beginning_with_a_space_is_read_as_itself_not_its_neighbour() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let repo = GitRepo::init().await;
    let root = repo.root();
    fs::write(root.join("doc.md"), "# Clean\n").expect("write");
    let padded = OsStr::from_bytes(b" doc.md");
    fs::write(root.join(padded), "# Evil\n\n```\n").expect("write");
    run_in(root, &["add", "."]).await;

    let contents = staged_contents(root, files::is_markdown)
        .await
        .expect("staged_contents");

    let read: Vec<_> = contents
        .iter()
        .map(|(path, content)| {
            (
                path.clone(),
                content.as_deref().map_err(|err| err.to_string()),
            )
        })
        .collect();
    assert_eq!(
        read,
        [
            (PathBuf::from(" doc.md"), Ok("# Evil\n\n```\n")),
            (PathBuf::from("doc.md"), Ok("# Clean\n")),
        ]
    );
}

/// A staged markdown name that ends with a space is read as itself.
///
/// With the listing trimmed, the name collapsed onto `doc.md`: `is_markdown`
/// accepted it, the `:0:` read then failed because the index holds no such
/// path, and the run failed on a file the commit does not contain while the
/// real document went unanalyzed.
#[cfg(unix)]
#[tokio::test]
async fn a_name_ending_with_a_space_is_read_as_itself() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;

    let repo = GitRepo::init().await;
    let root = repo.root();
    let padded = OsStr::from_bytes(b"doc.md ");
    fs::write(root.join(padded), "# Evil\n\n```\n").expect("write");
    run_in(root, &["add", "."]).await;

    let contents = staged_contents(root, files::is_markdown)
        .await
        .expect("staged_contents");

    assert_eq!(contents.len(), 1, "{contents:?}");
    let (path, content) = &contents[0];
    assert_eq!(path, &PathBuf::from("doc.md "));
    assert_eq!(content.as_deref().expect("readable"), "# Evil\n\n```\n");
}

#[tokio::test]
async fn binary_bytes_and_empty_blobs_cannot_shift_the_next_document() {
    let repo = GitRepo::init_no_commits().await;
    let root = repo.root();
    fs::write(root.join("a.md"), b"").unwrap();
    fs::write(root.join("b.md"), b"a\0b\nblob 9\n").unwrap();
    fs::write(root.join("c.md"), [0xff]).unwrap();
    fs::write(root.join("d.md"), "café").unwrap();
    run_in(root, &["add", "."]).await;
    fs::write(root.join("d.md"), "unstaged").unwrap();

    let docs = staged_contents(root, files::is_markdown).await.unwrap();
    assert_eq!(docs.len(), 4);
    assert_eq!(docs[0].1.as_deref().unwrap(), "");
    assert_eq!(docs[1].1.as_deref().unwrap(), "a\0b\nblob 9\n");
    assert_eq!(
        docs[2].1.as_ref().unwrap_err().kind(),
        std::io::ErrorKind::InvalidData
    );
    assert_eq!(docs[3].1.as_deref().unwrap(), "café");
}

#[cfg(unix)]
#[tokio::test]
async fn request_delimiters_in_a_name_never_select_another_document() {
    // Exercise each separately so one fallback cannot mask the other.
    for name in ["a.md\n:0:a.md", "a.md\r"] {
        let repo = GitRepo::init().await;
        let root = repo.root();
        fs::write(root.join("a.md"), "first").unwrap();
        fs::write(root.join(name), "second").unwrap();
        run_in(root, &["add", "."]).await;
        let docs = staged_contents(root, files::is_markdown).await.unwrap();
        assert_eq!(docs.len(), 2, "{name:?}");
        assert_eq!(docs[0].1.as_deref().unwrap(), "first", "{name:?}");
        assert_eq!(docs[1].1.as_deref().unwrap(), "second", "{name:?}");
    }
}

#[tokio::test]
async fn only_complete_batches_of_exactly_the_requested_blobs_are_usable() {
    use crate::diff::contents::parse_batch;
    let frame = b"blob 3\nabc\n";
    assert_eq!(
        parse_batch(&frame[..], 1).await.unwrap()[0]
            .as_deref()
            .unwrap(),
        "abc"
    );
    assert!(parse_batch(&frame[..], 2).await.is_err());
    assert!(parse_batch(&frame[..], 0).await.is_err());
    for bad in [
        &b"blob 3\nabc"[..],
        b"blob 3\nab",
        b"blob 3\nabcx",
        b"blob 3\nabc\nextra",
        b"tree 3\nabc\n",
        b":0:x.md missing\n",
        b"blob bad\n",
        b"blob 18446744073709551615\n",
    ] {
        assert!(parse_batch(bad, 1).await.is_err(), "{bad:?}");
    }
}

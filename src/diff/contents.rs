//! Staged blobs in request order, always from the committing index.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};

use futures::StreamExt;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, BufReader};

use super::CONTENT_READ_CONCURRENCY;
use super::git::{GitEnv, spawn_git_bytes, spawn_git_io};

/// Limit the files retried if Git cannot read a batch.
const BATCH_SIZE: usize = 128;

pub(super) async fn read(
    root: &Path,
    paths: &[PathBuf],
    env: GitEnv<'_>,
) -> Vec<io::Result<String>> {
    let mut contents = Vec::with_capacity(paths.len());
    for chunk in paths.chunks(BATCH_SIZE) {
        let specs: Vec<_> = chunk
            .iter()
            .map(|path| {
                // State the stage explicitly: otherwise Git interprets a leading
                // `0:` in the filename as a stage number. Preserve non-UTF-8 names.
                let mut spec = OsString::from(":0:");
                spec.push(path);
                spec
            })
            .collect();
        if let Some(blobs) = batch(root, &specs, env).await {
            contents.extend(blobs);
            continue;
        }

        // A single read, a name outside the line protocol, or a failed batch.
        // Ask Git individually to retain exact per-file errors and never use
        // a partial batch as evidence that any document was checked.
        let mut reads = futures::stream::iter(specs)
            .map(|spec| async move {
                let args = [OsStr::new("cat-file"), OsStr::new("blob"), &spec];
                spawn_git_bytes(root, &args, env)
                    .await
                    .map_err(io::Error::other)
                    .and_then(decode)
            })
            .buffered(CONTENT_READ_CONCURRENCY);
        while let Some(blob) = reads.next().await {
            contents.push(blob);
        }
    }
    contents
}

async fn batch(
    root: &Path,
    specs: &[OsString],
    env: GitEnv<'_>,
) -> Option<Vec<io::Result<String>>> {
    if let [_] = specs {
        return None;
    }
    let mut input = Vec::new();
    for spec in specs {
        // Git accepts CRLF input, so a trailing CR would name another file.
        let name = spec.as_encoded_bytes();
        if name.contains(&b'\n') || name.ends_with(b"\r") {
            return None;
        }
        input.extend_from_slice(name);
        input.push(b'\n');
    }
    spawn_git_io(
        root,
        &["cat-file", "--batch=%(objecttype) %(objectsize)"],
        env,
        Some(&input),
        async |stdout| parse_batch(stdout, specs.len()).await,
    )
    .await
    .ok()
}

/// Only headers are lines. Blobs may contain newlines, NULs or another header.
/// Missing objects and non-blobs require individual diagnostics from Git.
pub(super) async fn parse_batch(
    stdout: impl AsyncRead + Unpin,
    count: usize,
) -> io::Result<Vec<io::Result<String>>> {
    let mut reader = BufReader::new(stdout);
    let mut blobs = Vec::with_capacity(count);
    let mut header = String::new();
    for _ in 0..count {
        header.clear();
        reader.read_line(&mut header).await?;
        let size = header
            .strip_prefix("blob ")
            .and_then(|n| n.strip_suffix('\n'))
            .and_then(|n| n.parse().ok())
            .ok_or(io::ErrorKind::InvalidData)?;
        let mut blob = Vec::new();
        (&mut reader).take(size).read_to_end(&mut blob).await?;
        // A short body leaves no terminator and read_u8 reports EOF.
        if reader.read_u8().await? != b'\n' {
            return Err(io::ErrorKind::InvalidData.into());
        }
        blobs.push(decode(blob));
    }
    if !reader.fill_buf().await?.is_empty() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(blobs)
}

fn decode(blob: Vec<u8>) -> io::Result<String> {
    String::from_utf8(blob).map_err(|_| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            "stream did not contain valid UTF-8",
        )
    })
}

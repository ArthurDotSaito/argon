use std::collections::{HashMap, HashSet};
use std::path::Path;

use super::error::Result;
use super::invocation::{FETCH_TIMEOUT, Invocation, WORKTREE_TIMEOUT};
use super::layout::{pr_ref, relative_repo_path};

const PATHSPEC_CHUNK: usize = 100;
const FETCH_CHUNK: usize = 500;
const OID_LENS: [usize; 2] = [40, 64];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TreeEntry {
    pub path: String,
    pub oid: String,
}

fn is_object_id(oid: &str) -> bool {
    OID_LENS.contains(&oid.len()) && oid.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub(super) fn parse_ls_tree(output: &[u8]) -> Vec<TreeEntry> {
    output
        .split(|byte| *byte == 0)
        .filter_map(|record| {
            let record = std::str::from_utf8(record).ok()?;
            let (meta, path) = record.split_once('\t')?;
            let mut fields = meta.split(' ');
            let (_mode, kind, oid) = (fields.next()?, fields.next()?, fields.next()?);
            (kind == "blob" && is_object_id(oid)).then(|| TreeEntry {
                path: path.to_owned(),
                oid: oid.to_owned(),
            })
        })
        .collect()
}

pub(super) fn parse_missing(batch_check: &str) -> Vec<String> {
    batch_check
        .lines()
        .filter_map(|line| {
            let (oid, rest) = line.split_once(' ')?;
            (rest.trim() == "missing" && is_object_id(oid)).then(|| oid.to_owned())
        })
        .collect()
}

pub(super) fn parse_batch(output: &[u8]) -> HashMap<String, Vec<u8>> {
    let mut blobs = HashMap::new();
    let mut rest = output;
    while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
        let header = String::from_utf8_lossy(&rest[..end]).into_owned();
        rest = &rest[end + 1..];
        let mut fields = header.split(' ');
        let (Some(oid), Some(kind)) = (fields.next(), fields.next()) else {
            break;
        };
        if kind == "missing" {
            continue;
        }
        let Some(size) = fields.next().and_then(|size| size.parse::<usize>().ok()) else {
            break;
        };
        if rest.len() < size {
            break;
        }
        if kind == "blob" {
            blobs.insert(oid.to_owned(), rest[..size].to_vec());
        }
        rest = rest.get(size + 1..).unwrap_or_default();
    }
    blobs
}

fn lines(items: &[String]) -> Vec<u8> {
    let mut input = items.join("\n").into_bytes();
    input.push(b'\n');
    input
}

async fn merge_base(mirror: &Path, base_sha: &str, number: u64) -> String {
    let merged = Invocation::git(mirror)
        .no_lazy_fetch()
        .args(["merge-base", base_sha, &pr_ref(number)])
        .run(WORKTREE_TIMEOUT)
        .await;
    match merged {
        Ok(sha) if !sha.is_empty() => sha,
        Ok(_) => {
            tracing::warn!("merge base is empty; using the base commit");
            base_sha.to_owned()
        }
        Err(error) => {
            tracing::warn!(%error, "failed to compute the merge base; using the base commit");
            base_sha.to_owned()
        }
    }
}

async fn tree_entries(
    mirror: &Path,
    commit: &str,
    paths: &[String],
) -> Result<HashMap<String, String>> {
    let mut entries = HashMap::new();
    for chunk in paths.chunks(PATHSPEC_CHUNK) {
        let output = Invocation::git(mirror)
            .no_lazy_fetch()
            .args(["--literal-pathspecs", "ls-tree", "-r", "-z", commit, "--"])
            .args(chunk)
            .run_bytes(WORKTREE_TIMEOUT)
            .await?;
        entries.extend(
            parse_ls_tree(&output)
                .into_iter()
                .map(|entry| (entry.path, entry.oid)),
        );
    }
    Ok(entries)
}

async fn missing_blobs(mirror: &Path, oids: &[String]) -> Result<Vec<String>> {
    let output = Invocation::git(mirror)
        .no_lazy_fetch()
        .args(["cat-file", "--batch-check"])
        .run_with_input(lines(oids), WORKTREE_TIMEOUT)
        .await?;
    Ok(parse_missing(&String::from_utf8_lossy(&output)))
}

async fn fetch_blobs(mirror: &Path, host: &str, oids: &[String]) -> Result<()> {
    for chunk in oids.chunks(FETCH_CHUNK) {
        Invocation::git_authenticated(mirror, host)
            .args([
                "-c",
                "fetch.negotiationAlgorithm=noop",
                "fetch",
                "origin",
                "--no-tags",
                "--no-write-fetch-head",
                "--recurse-submodules=no",
                "--filter=blob:none",
                "--stdin",
            ])
            .run_with_input(lines(chunk), FETCH_TIMEOUT)
            .await?;
    }
    Ok(())
}

async fn read_blobs(mirror: &Path, oids: &[String]) -> Result<HashMap<String, Vec<u8>>> {
    let output = Invocation::git(mirror)
        .no_lazy_fetch()
        .args(["cat-file", "--batch"])
        .run_with_input(lines(oids), FETCH_TIMEOUT)
        .await?;
    Ok(parse_batch(&output))
}

async fn write_blob(out_dir: &Path, relative: &Path, content: &[u8]) -> std::io::Result<()> {
    let target = out_dir.join(relative);
    if let Some(parent) = target.parent() {
        tokio::fs::create_dir_all(parent).await?;
    }
    tokio::fs::write(target, content).await
}

pub(super) async fn write(
    mirror: &Path,
    host: &str,
    number: u64,
    base_sha: &str,
    paths: &[String],
    out_dir: &Path,
) -> Result<Vec<String>> {
    let commit = merge_base(mirror, base_sha, number).await;
    let entries = tree_entries(mirror, &commit, paths).await?;
    let mut oids: Vec<String> = entries.values().cloned().collect();
    oids.sort();
    oids.dedup();
    if oids.is_empty() {
        return Ok(paths.to_vec());
    }
    let missing = missing_blobs(mirror, &oids).await?;
    if !missing.is_empty()
        && let Err(error) = fetch_blobs(mirror, host, &missing).await
    {
        tracing::warn!(%error, count = missing.len(), "failed to fetch the base blobs");
    }
    let blobs = read_blobs(mirror, &oids).await?;

    let mut written = HashSet::new();
    let mut unreadable = Vec::new();
    for path in paths {
        let stored = entries.get(path).and_then(|oid| blobs.get(oid));
        let relative = relative_repo_path(path);
        let (Some(content), Some(relative)) = (stored, relative) else {
            unreadable.push(path.clone());
            continue;
        };
        if !written.insert(relative.to_string_lossy().to_lowercase()) {
            tracing::warn!(path, "skipping a base file whose name collides by case");
            unreadable.push(path.clone());
            continue;
        }
        if let Err(error) = write_blob(out_dir, &relative, content).await {
            tracing::warn!(%error, path, "failed to write a base file");
            unreadable.push(path.clone());
        }
    }
    Ok(unreadable)
}

#[cfg(test)]
mod tests {
    use super::*;

    const OID_A: &str = "980a0d5f19a64b4b30a87d4206aade58726b60e3";
    const OID_B: &str = "1111111111111111111111111111111111111111";

    #[test]
    fn ls_tree_output_keeps_only_blobs_with_their_paths() {
        let output = format!(
            "100644 blob {OID_A}\tsrc/a b.rs\0160000 commit {OID_B}\tvendor/lib\0120000 blob {OID_B}\tlink\0"
        );

        let entries = parse_ls_tree(output.as_bytes());

        assert_eq!(
            entries,
            [
                TreeEntry {
                    path: "src/a b.rs".into(),
                    oid: OID_A.into()
                },
                TreeEntry {
                    path: "link".into(),
                    oid: OID_B.into()
                },
            ]
        );
    }

    #[test]
    fn batch_check_lists_the_missing_objects() {
        let output = format!("{OID_A} missing\n{OID_B} blob 12\n");

        assert_eq!(parse_missing(&output), [OID_A]);
    }

    #[test]
    fn only_hex_object_ids_reach_the_fetch() {
        let forged = "+refs/heads/main:refs/heads/x-padding-padding-padding";
        let output = format!("100644 blob {forged}\tsrc/a.rs\0");
        assert!(parse_ls_tree(output.as_bytes()).is_empty());
        assert!(parse_missing(&format!("{forged} missing\n")).is_empty());
        assert!(parse_missing(&format!("{} missing\n", "g".repeat(40))).is_empty());
    }

    #[test]
    fn batch_output_is_split_by_size_and_skips_missing_objects() {
        let mut output = format!("{OID_A} blob 5\nhel\nl\n").into_bytes();
        output.extend(format!("{OID_B} missing\n").bytes());
        output.extend(format!("{OID_B} blob 0\n\n").bytes());

        let blobs = parse_batch(&output);

        assert_eq!(blobs.len(), 2);
        assert_eq!(blobs[OID_A], b"hel\nl");
        assert_eq!(blobs[OID_B], b"");
    }

    #[test]
    fn a_truncated_batch_output_keeps_only_the_complete_blobs() {
        let output = format!("{OID_A} blob 3\nabc\n{OID_B} blob 50\nshort");

        let blobs = parse_batch(output.as_bytes());

        assert_eq!(blobs.len(), 1);
        assert_eq!(blobs[OID_A], b"abc");
    }
}

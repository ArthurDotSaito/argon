use std::io;
use std::path::{Path, PathBuf};

use argon_github::{FileStatus, PrFile};

use super::unified_diff;
use crate::agents::labels;

const BEFORE_DIR_NAME: &str = "antes";
const NO_PATCH_MARKER: &str = "# sem patch:";
const NO_BEFORE_MARKER: &str = "# sem versão anterior:";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewPaths {
    pub diff_file: String,
    pub before_dir: String,
}

impl ReviewPaths {
    pub fn pending() -> Self {
        Self {
            diff_file: labels::REVIEW_PATH_PENDING.to_owned(),
            before_dir: labels::REVIEW_PATH_PENDING.to_owned(),
        }
    }

    pub fn under(context_dir: &Path, repo: &str, number: u64) -> Self {
        Self {
            diff_file: diff_file_path(context_dir, repo, number)
                .display()
                .to_string(),
            before_dir: before_dir_path(context_dir, repo, number)
                .display()
                .to_string(),
        }
    }
}

fn pr_slug(repo: &str, number: u64) -> String {
    format!("{}__{number}", repo.replace('/', "__"))
}

pub fn diff_file_path(context_dir: &Path, repo: &str, number: u64) -> PathBuf {
    context_dir.join(format!("{}.diff", pr_slug(repo, number)))
}

pub fn before_dir_path(context_dir: &Path, repo: &str, number: u64) -> PathBuf {
    context_dir
        .join(BEFORE_DIR_NAME)
        .join(pr_slug(repo, number))
}

pub fn write_diff_file(
    dir: &Path,
    repo: &str,
    number: u64,
    files: &[PrFile],
    without_before: &[String],
) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let mut content = unified_diff(files);
    for file in files.iter().filter(|file| file.patch.is_none()) {
        content.push_str(&format!("{NO_PATCH_MARKER} {}\n", file.path));
    }
    for path in without_before {
        content.push_str(&format!("{NO_BEFORE_MARKER} {path}\n"));
    }
    let target = diff_file_path(dir, repo, number);
    std::fs::write(&target, content)?;
    Ok(target)
}

pub fn base_file_paths(files: &[PrFile]) -> Vec<String> {
    files
        .iter()
        .filter(|file| file.status != FileStatus::Added && file.patch.is_some())
        .map(|file| {
            file.previous_path
                .as_deref()
                .unwrap_or(&file.path)
                .to_owned()
        })
        .collect()
}

pub fn files_without_before(files: &[PrFile], unreadable: Option<&[String]>) -> Vec<String> {
    files
        .iter()
        .filter(|file| file.status != FileStatus::Added && file.patch.is_some())
        .filter(|file| {
            let base = file.previous_path.as_deref().unwrap_or(&file.path);
            unreadable.is_none_or(|paths| paths.iter().any(|path| path == base))
        })
        .map(|file| file.path.clone())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, previous: Option<&str>, status: FileStatus, patch: Option<&str>) -> PrFile {
        PrFile {
            path: path.into(),
            previous_path: previous.map(Into::into),
            status,
            additions: 1,
            deletions: 0,
            patch: patch.map(Into::into),
            sha: None,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("argon-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn review_paths_live_under_the_context_dir() {
        let context = Path::new("ctx").join("rel-ctx-abc");

        let paths = ReviewPaths::under(&context, "acme/api", 42);

        assert_eq!(
            paths.diff_file,
            context.join("acme__api__42.diff").display().to_string()
        );
        assert_eq!(
            paths.before_dir,
            context
                .join("antes")
                .join("acme__api__42")
                .display()
                .to_string()
        );
    }

    #[test]
    fn two_prs_of_the_same_repo_never_share_a_previous_version_folder() {
        let context = Path::new("ctx").join("rel-ctx-abc");

        let first = before_dir_path(&context, "acme/api", 42);
        let second = before_dir_path(&context, "acme/api", 43);

        assert_ne!(first, second);
        assert_eq!(second, context.join("antes").join("acme__api__43"));
        assert_ne!(
            diff_file_path(&context, "acme/api", 42),
            diff_file_path(&context, "acme/api", 43)
        );
    }

    #[test]
    fn pending_paths_use_the_pending_label() {
        let paths = ReviewPaths::pending();

        assert_eq!(paths.diff_file, labels::REVIEW_PATH_PENDING);
        assert_eq!(paths.before_dir, labels::REVIEW_PATH_PENDING);
    }

    #[test]
    fn diff_file_holds_the_patches_then_lists_the_files_without_one() {
        let dir = scratch("diff-file");
        let files = [
            file(
                "src/a.rs",
                None,
                FileStatus::Modified,
                Some("@@ -1 +1 @@\n-a\n+b"),
            ),
            file("assets/logo.png", None, FileStatus::Added, None),
            file("big.sql", None, FileStatus::Modified, None),
        ];

        let written =
            write_diff_file(&dir, "acme/api", 42, &files, &["big.sql".to_owned()]).unwrap();

        let content = std::fs::read_to_string(&written).unwrap();
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(written, dir.join("acme__api__42.diff"));
        assert_eq!(
            content,
            "diff --git a/src/a.rs b/src/a.rs\n--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1 +1 @@\n-a\n+b\n\
             # sem patch: assets/logo.png\n# sem patch: big.sql\n\
             # sem versão anterior: big.sql\n"
        );
    }

    #[test]
    fn files_without_a_previous_version_exclude_added_and_patchless_files() {
        let files = [
            file("new.rs", None, FileStatus::Added, Some("+x")),
            file("src/a.rs", None, FileStatus::Modified, Some("+x")),
            file(
                "src/b.rs",
                Some("src/old_b.rs"),
                FileStatus::Renamed,
                Some("+x"),
            ),
            file("big.sql", None, FileStatus::Modified, None),
        ];

        assert_eq!(files_without_before(&files, None), ["src/a.rs", "src/b.rs"]);
        assert_eq!(
            files_without_before(&files, Some(&["src/old_b.rs".to_owned()])),
            ["src/b.rs"]
        );
        assert!(files_without_before(&files, Some(&[])).is_empty());
    }

    #[test]
    fn base_files_skip_added_and_patchless_files_and_follow_renames() {
        let files = [
            file("new.rs", None, FileStatus::Added, Some("+x")),
            file("src/a.rs", None, FileStatus::Modified, Some("+x")),
            file(
                "src/b.rs",
                Some("src/old_b.rs"),
                FileStatus::Renamed,
                Some("+x"),
            ),
            file("gone.rs", None, FileStatus::Removed, Some("-x")),
            file("big.sql", None, FileStatus::Modified, None),
            file("logo.png", None, FileStatus::Modified, None),
        ];

        assert_eq!(
            base_file_paths(&files),
            ["src/a.rs", "src/old_b.rs", "gone.rs"]
        );
    }
}

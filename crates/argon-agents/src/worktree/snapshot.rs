use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use chrono::{DateTime, Utc};

use super::error::Result;
use super::invocation::{CLONE_TIMEOUT, FETCH_TIMEOUT, Invocation, WORKTREE_TIMEOUT};
use super::layout::{
    DEFAULT_REF, RepoRef, is_snapshot_dir_name, is_snapshot_path, mirror_dir, snapshot_dir_name,
    validate_host, worktree_parent,
};
use super::scan::{FoundWorktree, key};
use super::{
    WorktreeError, WorktreeManager, add_worktree, canonical_root, canonical_within, checkout,
    default_fetch_args, mirror, prune, unlock, unregister,
};

const SNAPSHOT_TIMEOUT: Duration = FETCH_TIMEOUT;
const FIRST_SNAPSHOT_TIMEOUT: Duration = CLONE_TIMEOUT;
pub(super) const RECENT_GRACE: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    pub path: PathBuf,
    pub sha: String,
    pub branch: String,
    pub fetched_at: DateTime<Utc>,
}

pub(super) fn removable_snapshots(
    existing: &[PathBuf],
    referenced: &[PathBuf],
    latest: &Path,
) -> Vec<PathBuf> {
    let referenced: Vec<String> = referenced.iter().map(|path| key(path)).collect();
    let latest = key(latest);
    existing
        .iter()
        .filter(|path| is_snapshot_path(path))
        .filter(|path| {
            let path = key(path);
            path != latest && !referenced.contains(&path)
        })
        .cloned()
        .collect()
}

pub fn stale_snapshots(
    found: &[FoundWorktree],
    referenced: &[PathBuf],
    older_than: SystemTime,
) -> Vec<PathBuf> {
    let snapshots: Vec<&FoundWorktree> = found
        .iter()
        .filter(|worktree| is_snapshot_path(&worktree.path))
        .collect();
    let mut parents: Vec<String> = Vec::new();
    let mut stale = Vec::new();
    for snapshot in &snapshots {
        let Some(parent) = snapshot.path.parent() else {
            continue;
        };
        let parent_key = key(parent);
        if parents.contains(&parent_key) {
            continue;
        }
        let siblings: Vec<&&FoundWorktree> = snapshots
            .iter()
            .filter(|other| other.path.parent().map(key).as_deref() == Some(parent_key.as_str()))
            .collect();
        let Some(latest) = siblings
            .iter()
            .max_by_key(|other| (other.modified, key(&other.path)))
        else {
            continue;
        };
        let paths: Vec<PathBuf> = siblings.iter().map(|other| other.path.clone()).collect();
        stale.extend(
            removable_snapshots(&paths, referenced, &latest.path)
                .into_iter()
                .filter(|path| {
                    siblings
                        .iter()
                        .any(|other| key(&other.path) == key(path) && other.modified < older_than)
                }),
        );
        parents.push(parent_key);
    }
    stale
}

impl WorktreeManager {
    pub async fn prepare_snapshot(&self, host: &str, repo: &str) -> Result<Snapshot> {
        let host = validate_host(host)?;
        let repo = RepoRef::parse(repo)?;
        let repos_root = canonical_root(&self.repos_dir).await?;
        let worktrees_root = canonical_root(&self.worktrees_dir).await?;
        let mirror = mirror_dir(&repos_root, host, &repo);

        let lock = self.lock_for(&mirror);
        let _guard = lock.lock().await;

        mirror::ensure(host, &repo, &mirror).await?;
        let branch = mirror::default_branch(host, &mirror).await?;
        Invocation::git_authenticated(&mirror, host)
            .args(default_fetch_args(&branch))
            .run(FETCH_TIMEOUT)
            .await?;
        let fetched_at = Utc::now();
        let sha = Invocation::git(&mirror)
            .args([
                "rev-parse",
                "--verify",
                &format!("{DEFAULT_REF}^{{commit}}"),
            ])
            .run(WORKTREE_TIMEOUT)
            .await?;
        let name =
            snapshot_dir_name(&sha).ok_or_else(|| WorktreeError::InvalidRepo(sha.clone()))?;
        prune(&mirror).await?;

        let target = worktree_parent(&worktrees_root, host, &repo).join(name);
        self.touch_snapshot(&target);
        if !self.snapshot_is_current(&target, &sha).await {
            unlock(&mirror, &target).await;
            if tokio::fs::try_exists(&target).await? {
                canonical_within(&worktrees_root, &target)?;
                if unregister(&mirror, &target).await.is_err() {
                    tokio::fs::remove_dir_all(&target).await?;
                    prune(&mirror).await?;
                }
            }
            add_worktree(&mirror, host, &target, &sha).await?;
            checkout::mark_ready(&target).await?;
        }
        Ok(Snapshot {
            path: target,
            sha,
            branch,
            fetched_at,
        })
    }

    pub async fn prune_snapshots(
        &self,
        host: &str,
        repo: &str,
        latest: &Path,
        referenced: &[PathBuf],
    ) -> Result<()> {
        let host = validate_host(host)?;
        let repo = RepoRef::parse(repo)?;
        let repos_root = canonical_root(&self.repos_dir).await?;
        let worktrees_root = canonical_root(&self.worktrees_dir).await?;
        let mirror = mirror_dir(&repos_root, host, &repo);
        let lock = self.lock_for(&mirror);
        let _guard = lock.lock().await;
        let parent = worktree_parent(&worktrees_root, host, &repo);
        let mut existing = Vec::new();
        if let Ok(mut entries) = tokio::fs::read_dir(&parent).await {
            while let Ok(Some(entry)) = entries.next_entry().await {
                if entry.file_name().to_str().is_some_and(is_snapshot_dir_name) {
                    existing.push(entry.path());
                }
            }
        }
        let mut keep = referenced.to_vec();
        keep.extend(self.recent_snapshots());
        self.remove_snapshot_list(&removable_snapshots(&existing, &keep, latest), false)
            .await;
        Ok(())
    }

    pub async fn remove_snapshots(&self, paths: &[PathBuf]) {
        self.remove_snapshot_list(paths, true).await;
    }

    pub fn snapshot_timeout(&self, host: &str, repo: &str) -> Duration {
        let mirror_exists = validate_host(host).ok().is_some_and(|host| {
            RepoRef::parse(repo).is_ok_and(|repo| {
                mirror_dir(&self.repos_dir, host, &repo)
                    .join(".git")
                    .exists()
            })
        });
        if mirror_exists {
            SNAPSHOT_TIMEOUT
        } else {
            FIRST_SNAPSHOT_TIMEOUT
        }
    }

    async fn remove_snapshot_list(&self, paths: &[PathBuf], take_lock: bool) {
        let recent: Vec<String> = self
            .recent_snapshots()
            .iter()
            .map(|path| key(path))
            .collect();
        for path in paths {
            if !is_snapshot_path(path) || recent.contains(&key(path)) {
                continue;
            }
            let removed = match self.remove_checkout_with(path, take_lock).await {
                Err(WorktreeError::InvalidWorktree(_)) => {
                    match canonical_within(&self.worktrees_dir, path) {
                        Ok(partial) => tokio::fs::remove_dir_all(&partial)
                            .await
                            .map_err(WorktreeError::from),
                        Err(error) => Err(error),
                    }
                }
                other => other,
            };
            match removed {
                Ok(()) => tracing::info!(path = %path.display(), "removed unused snapshot"),
                Err(error) => {
                    tracing::warn!(path = %path.display(), %error, "failed to remove snapshot");
                }
            }
        }
    }

    async fn snapshot_is_current(&self, target: &Path, sha: &str) -> bool {
        checkout::is_ready(target).await
            && self
                .head_oid(target)
                .await
                .is_ok_and(|head| head.eq_ignore_ascii_case(sha))
    }

    fn touch_snapshot(&self, path: &Path) {
        let mut recent = self
            .recent_snapshots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        recent.retain(|_, touched| touched.elapsed() < RECENT_GRACE);
        recent.insert(path.to_path_buf(), Instant::now());
    }

    fn recent_snapshots(&self) -> Vec<PathBuf> {
        let recent = self
            .recent_snapshots
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        recent
            .iter()
            .filter(|(_, touched)| touched.elapsed() < RECENT_GRACE)
            .map(|(path, _)| path.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_are_compared_by_their_resolved_form_when_they_exist() {
        let root = std::env::temp_dir().join(format!("argon-snapshot-key-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let kept = root.join("a").join("rel-sha-aaaaaaaaaaa1");
        let latest = root.join("a").join("rel-sha-ccccccccccc3");
        let other = root.join("a").join("rel-sha-bbbbbbbbbbb2");
        for folder in [&kept, &latest, &other] {
            std::fs::create_dir_all(folder).unwrap();
        }
        let roundabout = |name: &str| root.join("a").join("..").join("a").join(name);

        let removable = removable_snapshots(
            &[kept.clone(), latest.clone(), other.clone()],
            &[roundabout("rel-sha-aaaaaaaaaaa1")],
            &roundabout("rel-sha-ccccccccccc3"),
        );

        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(removable, [other]);
    }

    #[test]
    fn a_reference_that_no_longer_exists_is_compared_by_its_normalized_text() {
        let gone = PathBuf::from("C:/Nowhere/wt/github.com/o/r/REL-SHA-aaaaaaaaaaa1/");
        let existing = [PathBuf::from(
            "c:/nowhere/wt/github.com/o/r/rel-sha-aaaaaaaaaaa1",
        )];
        let latest = PathBuf::from("c:/nowhere/wt/github.com/o/r/rel-sha-ccccccccccc3");
        assert!(removable_snapshots(&existing, &[gone], &latest).is_empty());
    }

    fn snap(repo: &str, sha: &str) -> PathBuf {
        PathBuf::from(format!("C:/wt/github.com/{repo}/rel-sha-{sha}"))
    }

    #[test]
    fn unreferenced_older_snapshots_are_removable_and_the_latest_never_is() {
        let latest = snap("o/r", "ccccccccccc3");
        let existing = [
            snap("o/r", "aaaaaaaaaaa1"),
            snap("o/r", "bbbbbbbbbbb2"),
            latest.clone(),
        ];
        let removable = removable_snapshots(&existing, &[], &latest);
        assert_eq!(removable, [existing[0].clone(), existing[1].clone()]);
    }

    #[test]
    fn a_snapshot_an_unarchived_session_references_is_kept_whatever_the_case_or_slashes() {
        let latest = snap("o/r", "ccccccccccc3");
        let existing = [snap("o/r", "aaaaaaaaaaa1"), snap("o/r", "bbbbbbbbbbb2")];
        let referenced = [PathBuf::from(r"c:\WT\github.com\o\r\rel-sha-aaaaaaaaaaa1\")];
        let removable = removable_snapshots(&existing, &referenced, &latest);
        assert_eq!(removable, [existing[1].clone()]);
    }

    #[test]
    fn only_snapshot_folders_are_ever_removable() {
        let latest = snap("o/r", "ccccccccccc3");
        let session_slot = PathBuf::from("C:/wt/github.com/o/r/rel-0190a3b27c11");
        let pr_slot = PathBuf::from("C:/wt/github.com/o/r/pr-1-0190a3b27c11");
        let removable = removable_snapshots(&[session_slot, pr_slot], &[], &latest);
        assert!(removable.is_empty());
    }

    fn found(path: PathBuf, age: u64, now: SystemTime) -> FoundWorktree {
        FoundWorktree {
            path,
            modified: now - Duration::from_secs(age),
        }
    }

    #[test]
    fn startup_cleanup_keeps_the_newest_per_repo_and_whatever_is_referenced() {
        let now = SystemTime::now();
        let tree = [
            found(snap("o/a", "aaaaaaaaaaa1"), 900, now),
            found(snap("o/a", "bbbbbbbbbbb2"), 600, now),
            found(snap("o/a", "ccccccccccc3"), 300, now),
            found(snap("o/b", "ddddddddddd4"), 900, now),
            found(PathBuf::from("C:/wt/github.com/o/a/pr-1-aaaa"), 900, now),
        ];
        let referenced = [snap("o/a", "aaaaaaaaaaa1")];
        let stale = stale_snapshots(&tree, &referenced, now - Duration::from_secs(60));
        assert_eq!(stale, [snap("o/a", "bbbbbbbbbbb2")]);
    }

    #[test]
    fn startup_cleanup_skips_snapshots_created_after_the_app_started() {
        let now = SystemTime::now();
        let tree = [
            found(snap("o/a", "aaaaaaaaaaa1"), 1, now),
            found(snap("o/a", "bbbbbbbbbbb2"), 600, now),
            found(snap("o/a", "ccccccccccc3"), 0, now),
        ];
        let stale = stale_snapshots(&tree, &[], now - Duration::from_secs(60));
        assert_eq!(stale, [snap("o/a", "bbbbbbbbbbb2")]);
    }
}

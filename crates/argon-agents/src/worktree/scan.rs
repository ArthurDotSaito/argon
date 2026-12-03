use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use super::WorktreeManager;
use super::layout::{is_context_dir_name, is_snapshot_path};

const SLOT_DEPTH: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundWorktree {
    pub path: PathBuf,
    pub modified: SystemTime,
}

fn walk(dir: &Path, depth: usize, out: &mut Vec<FoundWorktree>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        if !kind.is_dir() {
            continue;
        }
        let path = entry.path();
        if depth + 1 == SLOT_DEPTH {
            let modified = entry
                .metadata()
                .and_then(|meta| meta.modified())
                .unwrap_or(SystemTime::UNIX_EPOCH);
            out.push(FoundWorktree { path, modified });
        } else {
            walk(&path, depth + 1, out);
        }
    }
}

pub(super) fn key(path: &Path) -> String {
    let resolved = dunce::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    normalized(&resolved)
}

fn normalized(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "/")
        .trim_end_matches('/')
        .to_lowercase()
}

pub fn orphan_worktrees(
    found: &[FoundWorktree],
    known: &[PathBuf],
    older_than: SystemTime,
) -> Vec<PathBuf> {
    let known: HashSet<String> = known.iter().map(|path| key(path)).collect();
    found
        .iter()
        .filter(|worktree| worktree.modified < older_than)
        .filter(|worktree| !is_snapshot_path(&worktree.path))
        .filter(|worktree| !known.contains(&key(&worktree.path)))
        .map(|worktree| worktree.path.clone())
        .collect()
}

impl WorktreeManager {
    pub fn scan(&self) -> Vec<FoundWorktree> {
        let mut found = Vec::new();
        walk(&self.worktrees_dir, 0, &mut found);
        found
    }

    pub fn scan_contexts(&self) -> Vec<FoundWorktree> {
        let Ok(entries) = std::fs::read_dir(&self.sessions_dir) else {
            return Vec::new();
        };
        entries
            .flatten()
            .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
            .filter(|entry| entry.file_name().to_str().is_some_and(is_context_dir_name))
            .map(|entry| FoundWorktree {
                modified: entry
                    .metadata()
                    .and_then(|meta| meta.modified())
                    .unwrap_or(SystemTime::UNIX_EPOCH),
                path: entry.path(),
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn found(path: &str, age: u64, now: SystemTime) -> FoundWorktree {
        FoundWorktree {
            path: PathBuf::from(path),
            modified: now - Duration::from_secs(age),
        }
    }

    #[test]
    fn orphans_are_old_worktrees_without_a_session_row() {
        let now = SystemTime::now();
        let tree = [
            found(r"C:\wt\github.com\o\r\pr-1-aaaa", 600, now),
            found(r"C:\wt\github.com\o\r\pr-2-bbbb", 600, now),
            found(r"C:\wt\github.com\o\r\pr-3-cccc", 1, now),
            found(r"C:\wt\github.com\o\r\issue-4-dddd", 600, now),
            found(r"C:\wt\github.com\o\r\issue-5-eeee", 600, now),
        ];
        let known = [
            PathBuf::from("c:/WT/github.com/o/r/pr-1-aaaa/"),
            PathBuf::from("c:/WT/github.com/o/r/issue-5-eeee"),
        ];
        let orphans = orphan_worktrees(&tree, &known, now - Duration::from_secs(60));
        assert_eq!(
            orphans,
            [
                PathBuf::from(r"C:\wt\github.com\o\r\pr-2-bbbb"),
                PathBuf::from(r"C:\wt\github.com\o\r\issue-4-dddd")
            ]
        );
    }

    #[test]
    fn related_slot_is_found_at_the_same_depth_as_the_others() {
        let root = std::env::temp_dir().join(format!("argon-scan-rel-{}", std::process::id()));
        let manager = WorktreeManager::new(&argon_core::Paths {
            config_dir: root.join("config"),
            data_dir: root.clone(),
        });
        let session = "0190a3b27c117e2f9a10";
        let related = manager
            .planned_related_path("github.com", "o/r", session)
            .unwrap();
        let pr = manager
            .planned_path("github.com", "o/r", 3, session)
            .unwrap();
        std::fs::create_dir_all(related.join("src")).unwrap();
        std::fs::create_dir_all(&pr).unwrap();
        let mut found: Vec<PathBuf> = manager.scan().into_iter().map(|slot| slot.path).collect();
        std::fs::remove_dir_all(&root).unwrap();
        found.sort();
        let mut expected = vec![related, pr];
        expected.sort();
        assert_eq!(found, expected);
    }

    #[test]
    fn member_slot_is_scanned_and_kept_only_while_a_session_knows_it() {
        let root = std::env::temp_dir().join(format!("argon-scan-member-{}", std::process::id()));
        let manager = WorktreeManager::new(&argon_core::Paths {
            config_dir: root.join("config"),
            data_dir: root.clone(),
        });
        let member = manager
            .planned_member_path("github.com", "o/r", 9, "0190a3b27c117e2f9a10")
            .unwrap();
        std::fs::create_dir_all(member.join("src")).unwrap();
        let found = manager.scan();
        let contexts = manager.scan_contexts();
        std::fs::remove_dir_all(&root).unwrap();
        let later = SystemTime::now() + std::time::Duration::from_secs(60);

        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, member);
        assert!(contexts.is_empty());
        assert_eq!(
            orphan_worktrees(&found, &[], later),
            std::slice::from_ref(&member)
        );
        assert!(orphan_worktrees(&found, std::slice::from_ref(&member), later).is_empty());
    }

    #[test]
    fn scan_contexts_lists_only_context_directories() {
        let root = std::env::temp_dir().join(format!("argon-scan-ctx-{}", std::process::id()));
        let manager = WorktreeManager::new(&argon_core::Paths {
            config_dir: root.join("config"),
            data_dir: root.clone(),
        });
        let sessions = root.join("sessions");
        std::fs::create_dir_all(sessions.join("rel-ctx-abc")).unwrap();
        std::fs::create_dir_all(sessions.join("rel-abc")).unwrap();
        std::fs::write(sessions.join("rel-ctx-file"), "x").unwrap();
        let found = manager.scan_contexts();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, sessions.join("rel-ctx-abc"));
    }

    #[test]
    fn scan_lists_only_slot_directories() {
        let root = std::env::temp_dir().join(format!("argon-scan-{}", std::process::id()));
        let slot = root
            .join("github.com")
            .join("o")
            .join("r")
            .join("pr-1-aaaa");
        std::fs::create_dir_all(slot.join("src")).unwrap();
        std::fs::write(root.join("github.com").join("stray.txt"), "x").unwrap();
        let mut found = Vec::new();
        walk(&root, 0, &mut found);
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].path, slot);
    }
}

use std::path::{Component, Path, PathBuf};

use super::error::{Result, WorktreeError};

const SESSION_PREFIX_LEN: usize = 12;
const GIT_SUFFIX: &str = ".git";
const GITDIR_KEY: &str = "gitdir:";
const SYMREF_KEY: &str = "ref:";
const HEADS_PREFIX: &str = "refs/heads/";
const TMP_MARKER: &str = ".tmp-";
const RESERVED_NAMES: [&str; 4] = ["con", "prn", "aux", "nul"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct RepoRef {
    pub owner: String,
    pub name: String,
}

impl RepoRef {
    pub fn parse(input: &str) -> Result<RepoRef> {
        let invalid = || WorktreeError::InvalidRepo(input.to_string());
        let (owner, name) = input.trim().split_once('/').ok_or_else(invalid)?;
        let name = name.strip_suffix(GIT_SUFFIX).unwrap_or(name);
        if !is_safe_component(owner, true) || !is_safe_component(name, true) {
            return Err(invalid());
        }
        Ok(RepoRef {
            owner: owner.to_string(),
            name: name.to_string(),
        })
    }

    pub fn slug(&self) -> String {
        format!("{}/{}", self.owner, self.name)
    }
}

pub(super) fn validate_host(host: &str) -> Result<&str> {
    if is_safe_component(host, false) {
        Ok(host)
    } else {
        Err(WorktreeError::InvalidRepo(host.to_string()))
    }
}

pub(super) fn session_prefix(session: &str) -> Result<String> {
    let prefix: String = session.chars().take(SESSION_PREFIX_LEN).collect();
    let valid = !prefix.is_empty()
        && prefix
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
    if valid {
        Ok(prefix)
    } else {
        Err(WorktreeError::InvalidRepo(session.to_string()))
    }
}

pub(super) fn mirror_dir(repos_root: &Path, host: &str, repo: &RepoRef) -> PathBuf {
    repos_root.join(host).join(&repo.owner).join(&repo.name)
}

pub(super) fn worktree_parent(worktrees_root: &Path, host: &str, repo: &RepoRef) -> PathBuf {
    worktrees_root.join(host).join(&repo.owner).join(&repo.name)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum WorktreeKind {
    PullRequest,
    Issue,
    Related,
    Member,
}

const RELATED_DIR_PREFIX: &str = "rel";
const MEMBER_DIR_PREFIX: &str = "rel-pr";
const CONTEXT_DIR_MARKER: &str = "ctx";
const SNAPSHOT_MARKER: &str = "sha";
const SNAPSHOT_SHA_LEN: usize = 12;
const MIN_SHA_LEN: usize = 7;
const MAX_SHA_LEN: usize = 64;

impl WorktreeKind {
    fn dir_prefix(self) -> &'static str {
        match self {
            WorktreeKind::PullRequest => "pr",
            WorktreeKind::Issue => "issue",
            WorktreeKind::Related => RELATED_DIR_PREFIX,
            WorktreeKind::Member => MEMBER_DIR_PREFIX,
        }
    }

    pub(super) fn checks_out_pull_request(self) -> bool {
        matches!(self, WorktreeKind::PullRequest | WorktreeKind::Member)
    }
}

pub(crate) fn is_related_dir_name(name: &str) -> bool {
    name.strip_prefix(RELATED_DIR_PREFIX)
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|rest| !rest.is_empty())
}

pub(super) fn context_dir_name(session_prefix: &str) -> String {
    format!("{RELATED_DIR_PREFIX}-{CONTEXT_DIR_MARKER}-{session_prefix}")
}

pub(super) fn is_context_dir_name(name: &str) -> bool {
    name.strip_prefix(RELATED_DIR_PREFIX)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_prefix(CONTEXT_DIR_MARKER))
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|rest| !rest.is_empty())
}

pub(super) fn snapshot_dir_name(sha: &str) -> Option<String> {
    (is_commit_sha(sha) && sha.len() >= SNAPSHOT_SHA_LEN).then(|| {
        format!(
            "{RELATED_DIR_PREFIX}-{SNAPSHOT_MARKER}-{}",
            sha[..SNAPSHOT_SHA_LEN].to_ascii_lowercase()
        )
    })
}

pub(crate) fn is_snapshot_dir_name(name: &str) -> bool {
    name.strip_prefix(RELATED_DIR_PREFIX)
        .and_then(|rest| rest.strip_prefix('-'))
        .and_then(|rest| rest.strip_prefix(SNAPSHOT_MARKER))
        .and_then(|rest| rest.strip_prefix('-'))
        .is_some_and(|sha| {
            sha.len() == SNAPSHOT_SHA_LEN
                && sha
                    .chars()
                    .all(|ch| ch.is_ascii_digit() || ('a'..='f').contains(&ch))
        })
}

pub fn is_snapshot_path(path: &Path) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(is_snapshot_dir_name)
}

pub(super) fn is_commit_sha(sha: &str) -> bool {
    (MIN_SHA_LEN..=MAX_SHA_LEN).contains(&sha.len()) && sha.chars().all(|ch| ch.is_ascii_hexdigit())
}

pub(super) fn relative_repo_path(path: &str) -> Option<PathBuf> {
    let relative = Path::new(path);
    let plain = !path.is_empty()
        && relative.components().all(|part| match part {
            Component::Normal(name) => name.to_str().is_some_and(is_portable_segment),
            _ => false,
        });
    plain.then(|| relative.to_path_buf())
}

fn is_portable_segment(segment: &str) -> bool {
    const FORBIDDEN: [char; 7] = ['<', '>', ':', '"', '|', '?', '*'];
    let stem = segment.split('.').next().unwrap_or_default();
    !segment.contains(FORBIDDEN)
        && !segment.ends_with(['.', ' '])
        && !segment.chars().any(char::is_control)
        && !is_device_name(stem)
}

fn is_device_name(stem: &str) -> bool {
    let lower = stem.trim_end().to_ascii_lowercase();
    if RESERVED_NAMES.contains(&lower.as_str()) {
        return true;
    }
    let numbered = |prefix: &str| {
        lower
            .strip_prefix(prefix)
            .is_some_and(|digit| matches!(digit.as_bytes(), [b'1'..=b'9']))
    };
    numbered("com") || numbered("lpt")
}

pub(super) fn is_direct_context_child(root: &Path, path: &Path) -> bool {
    path.parent() == Some(root)
        && path
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(is_context_dir_name)
}

pub(super) fn worktree_dir_name(
    kind: WorktreeKind,
    number: Option<u64>,
    session_prefix: &str,
    suffix: Option<&str>,
) -> String {
    let mut name = kind.dir_prefix().to_owned();
    if let Some(number) = number {
        name.push_str(&format!("-{number}"));
    }
    name.push('-');
    name.push_str(session_prefix);
    if let Some(suffix) = suffix {
        name.push('-');
        name.push_str(suffix);
    }
    name
}

pub(super) fn pr_ref(number: u64) -> String {
    format!("refs/argon/pr-{number}")
}

pub(super) const DEFAULT_REF: &str = "refs/argon/default";

pub(super) fn parse_default_branch(ls_remote_output: &str) -> Option<String> {
    let target = ls_remote_output
        .lines()
        .find_map(|line| line.trim().strip_prefix(SYMREF_KEY))?
        .split_whitespace()
        .next()?;
    let branch = target.strip_prefix(HEADS_PREFIX)?;
    is_fetchable_branch(branch).then(|| branch.to_string())
}

pub(super) fn is_fetchable_branch(branch: &str) -> bool {
    const FORBIDDEN: [char; 7] = [':', '?', '*', '[', '\\', '~', '^'];
    !branch.is_empty()
        && !branch.starts_with('-')
        && !branch.contains("..")
        && !branch
            .chars()
            .any(|ch| ch.is_control() || FORBIDDEN.contains(&ch))
}

pub(super) fn tmp_clone_dir(mirror: &Path, pid: u32) -> Option<PathBuf> {
    let name = mirror.file_name()?.to_str()?;
    Some(mirror.with_file_name(format!("{name}{TMP_MARKER}{pid}")))
}

pub(super) fn is_tmp_clone_name(entry: &str, repo_name: &str) -> bool {
    entry
        .strip_prefix(repo_name)
        .and_then(|rest| rest.strip_prefix(TMP_MARKER))
        .is_some_and(|pid| !pid.is_empty() && pid.chars().all(|ch| ch.is_ascii_digit()))
}

pub(super) fn admin_dir_from_gitfile(worktree: &Path, contents: &str) -> Option<PathBuf> {
    let raw = contents
        .lines()
        .find_map(|line| line.trim().strip_prefix(GITDIR_KEY))?
        .trim();
    if raw.is_empty() {
        return None;
    }
    Some(worktree.join(raw))
}

pub(super) fn mirror_from_gitfile(worktree: &Path, contents: &str) -> Option<PathBuf> {
    let admin_dir = admin_dir_from_gitfile(worktree, contents)?;
    let worktrees_dir = admin_dir.parent()?;
    if worktrees_dir.file_name()? != "worktrees" {
        return None;
    }
    let git_dir = worktrees_dir.parent()?;
    if git_dir.file_name()? != GIT_SUFFIX {
        return None;
    }
    Some(git_dir.parent()?.to_path_buf())
}

fn is_safe_component(value: &str, allow_underscore: bool) -> bool {
    let allowed = |ch: char| {
        ch.is_ascii_alphanumeric() || ch == '-' || ch == '.' || (allow_underscore && ch == '_')
    };
    !value.is_empty()
        && value.chars().all(allowed)
        && !value.starts_with('-')
        && !value.ends_with('.')
        && !value.chars().all(|ch| ch == '.')
        && !is_reserved_name(value)
}

fn is_reserved_name(value: &str) -> bool {
    let stem = value
        .split('.')
        .next()
        .unwrap_or(value)
        .to_ascii_lowercase();
    if RESERVED_NAMES.contains(&stem.as_str()) {
        return true;
    }
    ["com", "lpt"].iter().any(|device| {
        stem.strip_prefix(device)
            .is_some_and(|digit| matches!(digit.as_bytes(), [b'1'..=b'9']))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo() -> RepoRef {
        RepoRef::parse("nuria-tech/nuria-auth").unwrap()
    }

    #[test]
    fn parses_owner_and_name() {
        assert_eq!(
            repo(),
            RepoRef {
                owner: "nuria-tech".into(),
                name: "nuria-auth".into()
            }
        );
        assert_eq!(repo().slug(), "nuria-tech/nuria-auth");
    }

    #[test]
    fn strips_git_suffix_and_whitespace() {
        let parsed = RepoRef::parse("  acme/widgets.git ").unwrap();
        assert_eq!(parsed.slug(), "acme/widgets");
    }

    #[test]
    fn keeps_dots_inside_names() {
        assert_eq!(RepoRef::parse("acme/site.io").unwrap().name, "site.io");
        assert_eq!(RepoRef::parse("acme/.github").unwrap().name, ".github");
    }

    #[test]
    fn rejects_malformed_repos() {
        for input in [
            "",
            "acme",
            "acme/",
            "/widgets",
            "acme/widgets/extra",
            "../widgets",
            "acme/..",
            "acme/.",
            "ac me/widgets",
            "acme\\widgets",
            "acme/wid:gets",
            "acme/.git",
            "acme/widgets.",
            "-acme/widgets",
            "acme/-widgets",
            "acme/...",
        ] {
            assert!(RepoRef::parse(input).is_err(), "{input} should be rejected");
        }
    }

    #[test]
    fn rejects_windows_reserved_names() {
        for input in [
            "acme/con",
            "acme/CON",
            "acme/nul.txt",
            "acme/Aux",
            "acme/prn",
            "acme/com1",
            "acme/COM9.log",
            "acme/lpt3",
            "lpt1/widgets",
        ] {
            assert!(RepoRef::parse(input).is_err(), "{input} should be rejected");
        }
        for input in ["acme/com0", "acme/com10", "acme/console", "acme/lpt"] {
            assert!(RepoRef::parse(input).is_ok(), "{input} should be accepted");
        }
    }

    #[test]
    fn validates_hosts() {
        assert_eq!(validate_host("github.com").unwrap(), "github.com");
        assert_eq!(
            validate_host("ghe.acme-corp.io").unwrap(),
            "ghe.acme-corp.io"
        );
        for host in ["", "..", "a/b", "host:8080", "a b", "a_b", "-host", "nul"] {
            assert!(validate_host(host).is_err(), "{host} should be rejected");
        }
    }

    #[test]
    fn session_prefix_takes_first_twelve_chars() {
        assert_eq!(
            session_prefix("0190a3b2-7c11-7e2f-9a10-123456789abc").unwrap(),
            "0190a3b2-7c1"
        );
        assert_eq!(session_prefix("abc").unwrap(), "abc");
    }

    #[test]
    fn session_prefix_rejects_unsafe_ids() {
        for session in ["", "../../x", "a/b", "ab cd"] {
            assert!(
                session_prefix(session).is_err(),
                "{session} should be rejected"
            );
        }
    }

    #[test]
    fn context_dir_name_is_a_valid_related_dir_name() {
        let name = context_dir_name("0190a3b2-7c1");
        assert_eq!(name, "rel-ctx-0190a3b2-7c1");
        assert!(is_related_dir_name(&name));
        assert!(is_context_dir_name(&name));
        for other in [
            "rel-0190a3b2-7c1",
            "rel-ctx-",
            "rel-ctx",
            "pr-1-ctx-abc",
            "ctx-abc",
        ] {
            assert!(!is_context_dir_name(other), "{other}");
        }
    }

    #[test]
    fn commit_shas_are_hex_only() {
        assert!(is_commit_sha("0190a3b27c117e2f9a10123456789abcdef01234"));
        assert!(is_commit_sha("abcdef1"));
        for sha in ["", "abc", "--help", "main", "abcdef1^{commit}", "abcdeg1"] {
            assert!(!is_commit_sha(sha), "{sha}");
        }
    }

    #[test]
    fn repo_paths_must_stay_inside_the_target_folder() {
        assert_eq!(
            relative_repo_path("src/api/mod.rs"),
            Some(Path::new("src").join("api").join("mod.rs"))
        );
        for path in ["", "../x", "src/../../x", "/etc/passwd", "./a"] {
            assert_eq!(relative_repo_path(path), None, "{path}");
        }
    }

    #[test]
    fn repo_paths_must_be_portable_to_windows() {
        for path in [
            "C:x",
            "a/b:stream",
            "con",
            "src/NUL.txt",
            "aux.tar.gz",
            "docs/Com1",
            "lpt9.log",
            "dir./file",
            "file.",
            "trail ",
            "a/b?.rs",
        ] {
            assert_eq!(relative_repo_path(path), None, "{path}");
        }
        for path in [
            "src/console.rs",
            "com10",
            "com0.txt",
            "lpt",
            "a b/c.rs",
            ".github/x",
        ] {
            assert!(relative_repo_path(path).is_some(), "{path}");
        }
    }

    #[test]
    fn only_a_context_dir_directly_under_the_root_is_removable() {
        let root = Path::new("data").join("sessions");
        assert!(is_direct_context_child(&root, &root.join("rel-ctx-abc")));
        assert!(!is_direct_context_child(&root, &root.join("rel-abc")));
        assert!(!is_direct_context_child(
            &root,
            &root.join("nested").join("rel-ctx-abc")
        ));
        assert!(!is_direct_context_child(&root, &root));
        assert!(!is_direct_context_child(
            &root,
            &Path::new("other").join("rel-ctx-abc")
        ));
    }

    #[test]
    fn builds_mirror_dir() {
        let repos = Path::new("data").join("repos");
        assert_eq!(
            mirror_dir(&repos, "github.com", &repo()),
            repos
                .join("github.com")
                .join("nuria-tech")
                .join("nuria-auth")
        );
    }

    #[test]
    fn builds_worktree_paths() {
        let root = Path::new("data").join("worktrees");
        let parent = worktree_parent(&root, "github.com", &repo());
        assert_eq!(
            parent,
            root.join("github.com")
                .join("nuria-tech")
                .join("nuria-auth")
        );
        assert_eq!(
            worktree_dir_name(WorktreeKind::PullRequest, Some(42), "0190a3b2-7c1", None),
            "pr-42-0190a3b2-7c1"
        );
        assert_eq!(
            worktree_dir_name(
                WorktreeKind::PullRequest,
                Some(42),
                "0190a3b2-7c1",
                Some("a1f0")
            ),
            "pr-42-0190a3b2-7c1-a1f0"
        );
    }

    #[test]
    fn issue_worktrees_use_the_issue_prefix() {
        assert_eq!(
            worktree_dir_name(WorktreeKind::Issue, Some(7), "0190a3b2-7c1", None),
            "issue-7-0190a3b2-7c1"
        );
        assert_eq!(
            worktree_dir_name(WorktreeKind::Issue, Some(7), "0190a3b2-7c1", Some("a1f0")),
            "issue-7-0190a3b2-7c1-a1f0"
        );
    }

    #[test]
    fn related_worktrees_have_no_number() {
        assert_eq!(
            worktree_dir_name(WorktreeKind::Related, None, "0190a3b2-7c1", None),
            "rel-0190a3b2-7c1"
        );
        assert_eq!(
            worktree_dir_name(WorktreeKind::Related, None, "0190a3b2-7c1", Some("a1f0")),
            "rel-0190a3b2-7c1-a1f0"
        );
    }

    #[test]
    fn member_worktrees_carry_the_pr_number_and_read_as_related() {
        let name = worktree_dir_name(WorktreeKind::Member, Some(42), "0190a3b2-7c1", None);
        assert_eq!(name, "rel-pr-42-0190a3b2-7c1");
        assert_eq!(
            worktree_dir_name(WorktreeKind::Member, Some(42), "0190a3b2-7c1", Some("a1f0")),
            "rel-pr-42-0190a3b2-7c1-a1f0"
        );
        assert!(is_related_dir_name(&name));
        assert!(!is_snapshot_dir_name(&name));
        assert!(!is_context_dir_name(&name));
        assert!(!is_snapshot_path(&Path::new("wt").join(&name)));
        assert_ne!(
            name,
            worktree_dir_name(WorktreeKind::Related, None, "0190a3b2-7c1", None)
        );
    }

    #[test]
    fn only_pull_request_and_member_slots_check_out_the_pr_head() {
        assert!(WorktreeKind::PullRequest.checks_out_pull_request());
        assert!(WorktreeKind::Member.checks_out_pull_request());
        assert!(!WorktreeKind::Issue.checks_out_pull_request());
        assert!(!WorktreeKind::Related.checks_out_pull_request());
    }

    #[test]
    fn snapshot_dir_names_use_the_first_twelve_hex_chars_and_read_as_related() {
        let sha = "EF2D37D3A1B2c3d4e5f60718293a4b5c6d7e8f90";
        let name = snapshot_dir_name(sha).unwrap();
        assert_eq!(name, "rel-sha-ef2d37d3a1b2");
        assert!(is_related_dir_name(&name));
        assert!(is_snapshot_dir_name(&name));
        assert!(snapshot_dir_name("ef2d37d").is_none());
        assert!(snapshot_dir_name("../../etc/passwd/not-a-sha-at-all").is_none());
    }

    #[test]
    fn only_exact_snapshot_names_are_snapshots() {
        for name in ["rel-sha-ef2d37d3a1b2", "rel-sha-000000000000"] {
            assert!(is_snapshot_dir_name(name), "{name}");
        }
        for name in [
            "rel-0190a3b27c11",
            "rel-ctx-0190a3b27c11",
            "rel-sha-ef2d37d3a1b",
            "rel-sha-ef2d37d3a1b2f",
            "rel-sha-EF2D37D3A1B2",
            "rel-sha-ef2d37d3a1bg",
            "pr-1-ef2d37d3a1b2",
            "sha-ef2d37d3a1b2",
        ] {
            assert!(!is_snapshot_dir_name(name), "{name}");
        }
        assert!(is_snapshot_path(Path::new("wt/o/r/rel-sha-ef2d37d3a1b2")));
        assert!(!is_snapshot_path(Path::new("wt/o/r/pr-1-ef2d37d3a1b2")));
    }

    #[test]
    fn builds_pr_ref() {
        assert_eq!(pr_ref(42), "refs/argon/pr-42");
    }

    #[test]
    fn builds_default_ref() {
        assert_eq!(DEFAULT_REF, "refs/argon/default");
    }

    #[test]
    fn parses_default_branch_from_ls_remote_symref() {
        let output = "ref: refs/heads/master\tHEAD\n7fd1a60b01f91b314f59955a4e4d4e80d8edf11d\tHEAD";
        assert_eq!(parse_default_branch(output), Some("master".to_string()));
        let slashed = "ref: refs/heads/release/2026.1\tHEAD\nabc\tHEAD\n";
        assert_eq!(
            parse_default_branch(slashed),
            Some("release/2026.1".to_string())
        );
    }

    #[test]
    fn rejects_ls_remote_output_without_a_usable_default_branch() {
        for output in [
            "",
            "7fd1a60b01f91b314f59955a4e4d4e80d8edf11d\tHEAD",
            "ref: refs/tags/v1\tHEAD",
            "ref: refs/heads/\tHEAD",
            "ref: refs/heads/-x\tHEAD",
            "ref: refs/heads/a..b\tHEAD",
            "ref: refs/heads/a:b\tHEAD",
        ] {
            assert_eq!(parse_default_branch(output), None, "{output:?}");
        }
    }

    #[test]
    fn builds_tmp_clone_dir_next_to_mirror() {
        let mirror = Path::new("repos")
            .join("github.com")
            .join("acme")
            .join("widgets");
        assert_eq!(
            tmp_clone_dir(&mirror, 4242),
            Some(mirror.with_file_name("widgets.tmp-4242"))
        );
    }

    #[test]
    fn recognizes_only_tmp_clones_of_the_same_repo() {
        assert!(is_tmp_clone_name("widgets.tmp-4242", "widgets"));
        assert!(!is_tmp_clone_name("widgets", "widgets"));
        assert!(!is_tmp_clone_name("widgets.tmp-", "widgets"));
        assert!(!is_tmp_clone_name("widgets.tmp-abc", "widgets"));
        assert!(!is_tmp_clone_name("gadgets.tmp-1", "widgets"));
        assert!(!is_tmp_clone_name("widgets2.tmp-1", "widgets"));
    }

    #[test]
    fn finds_admin_dir_in_gitfile() {
        let wt = Path::new("wt");
        assert_eq!(
            admin_dir_from_gitfile(wt, "gitdir: C:/m/.git/worktrees/pr-1\n"),
            Some(PathBuf::from("C:/m/.git/worktrees/pr-1"))
        );
        assert_eq!(admin_dir_from_gitfile(wt, "gitdir:  "), None);
        assert_eq!(admin_dir_from_gitfile(wt, "nothing"), None);
    }

    #[test]
    fn finds_mirror_from_absolute_gitfile() {
        let wt = Path::new("wt");
        let contents = "gitdir: C:/data/repos/github.com/acme/widgets/.git/worktrees/pr-1-abcd\n";
        assert_eq!(
            mirror_from_gitfile(wt, contents),
            Some(PathBuf::from("C:/data/repos/github.com/acme/widgets"))
        );
    }

    #[test]
    fn finds_mirror_from_relative_gitfile() {
        let wt = Path::new("data").join("worktrees").join("pr-1-abcd");
        let contents = "gitdir: ../../repos/widgets/.git/worktrees/pr-1-abcd";
        assert_eq!(
            mirror_from_gitfile(&wt, contents),
            Some(wt.join("../../repos/widgets"))
        );
    }

    #[test]
    fn ignores_gitfiles_that_are_not_linked_worktrees() {
        let wt = Path::new("wt");
        for contents in [
            "",
            "gitdir:",
            "ref: refs/heads/main",
            "gitdir: C:/data/widgets/.git",
            "gitdir: C:/data/widgets/.git/modules/sub",
            "gitdir: C:/data/widgets/other/worktrees/pr-1",
        ] {
            assert_eq!(mirror_from_gitfile(wt, contents), None, "{contents}");
        }
    }
}

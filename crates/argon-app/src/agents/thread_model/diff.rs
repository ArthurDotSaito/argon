use std::collections::HashMap;
use std::sync::Arc;

use argon_core::{Finding, Hunk, PrKey, ReviewMember, parse_patch};
use gpui_kit::Context;

use super::ThreadModel;
use crate::agents::diff_lines::DiffLines;
use crate::agents::finding_set::{DraftDestination, FindingSet};
use crate::inbox::InboxModel;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum DiffSource {
    Origin,
    Member(PrKey),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileDiff<'a> {
    Missing,
    NoText,
    Hunks(&'a [Hunk]),
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct PrFiles {
    lines: DiffLines,
    hunks: HashMap<String, Option<Vec<Hunk>>>,
}

impl PrFiles {
    pub fn new(files: impl IntoIterator<Item = (String, Option<String>)>) -> Self {
        let hunks: HashMap<String, Option<Vec<Hunk>>> = files
            .into_iter()
            .map(|(path, patch)| {
                let hunks = patch
                    .and_then(|patch| parse_patch(&patch).ok())
                    .filter(|hunks| !hunks.is_empty());
                (path, hunks)
            })
            .collect();
        let lines = DiffLines::from_hunks(
            hunks
                .iter()
                .map(|(path, hunks)| (path.as_str(), hunks.as_deref().unwrap_or_default())),
        );
        Self { lines, hunks }
    }

    pub fn file(&self, path: &str) -> FileDiff<'_> {
        match self.hunks.get(path) {
            None => FileDiff::Missing,
            Some(None) => FileDiff::NoText,
            Some(Some(hunks)) => FileDiff::Hunks(hunks),
        }
    }
}

#[derive(Debug, Clone)]
pub enum DiffState {
    Loading,
    Failed,
    Loaded(Arc<PrFiles>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LoadStep {
    Skip,
    Wait,
    Fetch,
}

fn load_step(current: Option<&DiffState>, reachable: bool) -> LoadStep {
    match (current, reachable) {
        (Some(_), _) => LoadStep::Skip,
        (None, false) => LoadStep::Wait,
        (None, true) => LoadStep::Fetch,
    }
}

fn retryable(current: Option<&DiffState>) -> bool {
    matches!(current, Some(DiffState::Failed))
}

fn loaded(result: Result<PrFiles, impl std::fmt::Display>, context: &str) -> DiffState {
    match result {
        Ok(files) => DiffState::Loaded(Arc::new(files)),
        Err(error) => {
            tracing::warn!(%error, context, "failed to load PR files");
            DiffState::Failed
        }
    }
}

fn members_to_load(
    members: &[ReviewMember],
    states: &HashMap<PrKey, DiffState>,
    findings: &FindingSet,
) -> Vec<PrKey> {
    let pending: Vec<&ReviewMember> = members
        .iter()
        .filter(|member| !states.contains_key(&member.pr))
        .collect();
    if pending.is_empty() {
        return Vec::new();
    }
    pending
        .into_iter()
        .filter(|member| findings.targets().any(|target| *target == member.pr_ref))
        .map(|member| member.pr.clone())
        .collect()
}

impl ThreadModel {
    pub fn finding_in_diff(
        &self,
        finding: &Finding,
        destination: &DraftDestination,
    ) -> Option<bool> {
        let state = match destination {
            DraftDestination::Origin => self.origin_diff.as_ref(),
            DraftDestination::Member { pr, .. } => self.member_diffs.get(pr),
            DraftDestination::Unknown(_) => None,
        };
        match state? {
            DiffState::Loaded(files) => Some(files.lines.contains(
                &finding.file,
                finding.line,
                finding.side,
            )),
            DiffState::Loading | DiffState::Failed => None,
        }
    }

    pub fn diff_state(&self, source: &DiffSource) -> Option<&DiffState> {
        match source {
            DiffSource::Origin => self.origin_diff.as_ref(),
            DiffSource::Member(pr) => self.member_diffs.get(pr),
        }
    }

    pub fn request_diff(&mut self, source: &DiffSource, cx: &mut Context<Self>) {
        match source {
            DiffSource::Origin => {
                self.origin_diff_wanted = true;
                self.load_origin_diff(cx);
            }
            DiffSource::Member(pr) => self.load_member_diff(pr, cx),
        }
    }

    pub fn retry_diff(&mut self, source: &DiffSource, cx: &mut Context<Self>) {
        if !retryable(self.diff_state(source)) {
            return;
        }
        match source {
            DiffSource::Origin => self.origin_diff = None,
            DiffSource::Member(pr) => {
                self.member_diffs.remove(pr);
            }
        }
        self.request_diff(source, cx);
        cx.notify();
    }

    pub(super) fn ensure_diff(&mut self, cx: &mut Context<Self>) {
        if self.origin_diff_wanted || !self.findings.is_empty() {
            self.load_origin_diff(cx);
        }
        for key in members_to_load(&self.members, &self.member_diffs, &self.findings) {
            self.load_member_diff(&key, cx);
        }
    }

    fn load_member_diff(&mut self, key: &PrKey, cx: &mut Context<Self>) {
        let target = self
            .members
            .iter()
            .find(|member| member.pr == *key)
            .map(|member| member.pr_ref.clone());
        let reachable = self.services.is_some() && target.is_some();
        if load_step(self.member_diffs.get(key), reachable) != LoadStep::Fetch {
            return;
        }
        let (Some(services), Some(target)) = (self.services.clone(), target) else {
            return;
        };
        self.member_diffs.insert(key.clone(), DiffState::Loading);
        let (repo, number) = (target.repo, target.number);
        let files = services.spawn_github(cx, key.host.clone(), move |client| async move {
            client
                .pr_files(&repo, number)
                .await
                .map(|files| PrFiles::new(files.into_iter().map(|file| (file.path, file.patch))))
        });
        let key = key.clone();
        cx.spawn(async move |this, cx| {
            let state = loaded(files.await, "joint review member");
            _ = this.update(cx, |this, cx| {
                this.member_diffs.insert(key, state);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn load_origin_diff(&mut self, cx: &mut Context<Self>) {
        if self.origin_diff.is_some() {
            return;
        }
        let pr = InboxModel::global(cx).and_then(|inbox| inbox.read(cx).pr(&self.info.pr).cloned());
        let reachable = self.services.is_some() && pr.is_some();
        if load_step(self.origin_diff.as_ref(), reachable) != LoadStep::Fetch {
            return;
        }
        let (Some(services), Some(pr)) = (self.services.clone(), pr) else {
            return;
        };
        self.origin_diff = Some(DiffState::Loading);
        let (repo, number) = (pr.repo.clone(), pr.number);
        let files = services.spawn_github(cx, pr.host.clone(), move |client| async move {
            client
                .pr_files(&repo, number)
                .await
                .map(|files| PrFiles::new(files.into_iter().map(|file| (file.path, file.patch))))
        });
        cx.spawn(async move |this, cx| {
            let state = loaded(files.await, "agent findings");
            _ = this.update(cx, |this, cx| {
                this.origin_diff = Some(state);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use argon_core::{PrRef, Severity, Side};
    use argon_store::{FindingState, StoredFinding};

    use super::*;

    const PATCH: &str = "@@ -1,1 +1,1 @@\n-a\n+b\n";

    #[test]
    fn files_tell_missing_binary_and_text_apart() {
        let files = PrFiles::new([
            ("src/a.rs".to_owned(), Some(PATCH.to_owned())),
            ("logo.png".to_owned(), None),
            ("broken.rs".to_owned(), Some("not a patch".to_owned())),
        ]);
        match files.file("src/a.rs") {
            FileDiff::Hunks(hunks) => assert_eq!(hunks.len(), 1),
            other => panic!("expected hunks, got {other:?}"),
        }
        assert_eq!(files.file("logo.png"), FileDiff::NoText);
        assert_eq!(files.file("broken.rs"), FileDiff::NoText);
        assert_eq!(files.file("src/b.rs"), FileDiff::Missing);
        assert!(files.lines.contains("src/a.rs", 1, Side::Right));
    }

    #[test]
    fn without_the_pr_in_the_inbox_the_load_waits_instead_of_failing() {
        assert_eq!(load_step(None, false), LoadStep::Wait);
        assert_eq!(load_step(None, true), LoadStep::Fetch);
    }

    #[test]
    fn a_requested_diff_is_never_fetched_twice() {
        let files = DiffState::Loaded(Arc::new(PrFiles::default()));
        for state in [DiffState::Loading, DiffState::Failed, files] {
            assert_eq!(load_step(Some(&state), true), LoadStep::Skip);
            assert_eq!(load_step(Some(&state), false), LoadStep::Skip);
        }
    }

    #[test]
    fn only_a_failure_can_be_retried_and_a_retry_fetches_again() {
        assert!(retryable(Some(&DiffState::Failed)));
        assert!(!retryable(Some(&DiffState::Loading)));
        assert!(!retryable(Some(&DiffState::Loaded(Arc::default()))));
        assert!(!retryable(None));
        assert_eq!(load_step(None, true), LoadStep::Fetch);
    }

    #[test]
    fn a_load_result_becomes_loaded_or_failed() {
        assert!(matches!(
            loaded(Ok::<_, String>(PrFiles::default()), "test"),
            DiffState::Loaded(_)
        ));
        assert!(matches!(
            loaded(Err::<PrFiles, _>("boom"), "test"),
            DiffState::Failed
        ));
    }

    fn member(id: &str, repo: &str, number: u64) -> ReviewMember {
        ReviewMember {
            pr: PrKey::new("github.com", id),
            pr_ref: PrRef::new(repo, number),
            allowed_files: Vec::new(),
            head_oid: None,
            worktree: PathBuf::from("/wt"),
        }
    }

    fn targeting(id: i64, target: PrRef) -> StoredFinding {
        StoredFinding {
            id,
            session_id: "s".to_owned(),
            finding: Finding {
                severity: Severity::Low,
                file: "a.rs".to_owned(),
                line: 1,
                side: Side::Right,
                title: "t".to_owned(),
                body: String::new(),
                suggestion: None,
                target: Some(target),
            },
            state: FindingState::New,
            target_pr_id: None,
        }
    }

    #[test]
    fn members_load_once_and_only_when_a_finding_targets_them() {
        let api = member("PR_2", "org/api", 2);
        let web = member("PR_3", "org/web", 3);
        let members = vec![api.clone(), web.clone()];
        let mut findings = FindingSet::default();
        findings.merge_stored(vec![targeting(1, api.pr_ref.clone())]);
        let mut states = HashMap::new();
        assert_eq!(
            members_to_load(&members, &states, &findings),
            vec![api.pr.clone()]
        );
        states.insert(api.pr.clone(), DiffState::Loading);
        assert!(members_to_load(&members, &states, &findings).is_empty());
        findings.merge_stored(vec![targeting(2, web.pr_ref.clone())]);
        assert_eq!(
            members_to_load(&members, &states, &findings),
            vec![web.pr.clone()]
        );
        assert!(members_to_load(&members, &states, &FindingSet::default()).is_empty());
    }
}

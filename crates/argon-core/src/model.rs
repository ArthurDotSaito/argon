use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::config::PermissionMode;

pub const DEFAULT_HOST: &str = "github.com";

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PrId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PrKey {
    pub host: String,
    pub id: PrId,
}

impl PrKey {
    pub fn new(host: impl Into<String>, id: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            id: PrId(id.into()),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RepoKey {
    pub host: String,
    pub repo: String,
}

impl RepoKey {
    pub fn new(host: impl Into<String>, repo: impl Into<String>) -> Self {
        Self {
            host: host.into(),
            repo: repo.into(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PrState {
    Open,
    Closed,
    Merged,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReviewDecision {
    Approved,
    ChangesRequested,
    ReviewRequired,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChecksState {
    Success,
    Failure,
    Pending,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Mergeable {
    Mergeable,
    Conflicting,
    Unknown,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ReviewState {
    Approved,
    ChangesRequested,
    Commented,
    Dismissed,
    Pending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(default)]
pub struct Involvement {
    pub requested: bool,
    pub assigned: bool,
    pub authored: bool,
    pub reviewed: bool,
    pub mentioned: bool,
    pub commented: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SubjectKind {
    Pr,
    Issue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SessionKind {
    Review,
    Plan,
    Summary,
}

impl SessionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Review => "review",
            Self::Plan => "plan",
            Self::Summary => "summary",
        }
    }

    pub fn is_read_only(self) -> bool {
        matches!(self, Self::Plan | Self::Summary)
    }

    pub fn pinned_mode(self, requested: PermissionMode) -> PermissionMode {
        match self {
            Self::Review => requested,
            Self::Plan => PermissionMode::Supervised,
            Self::Summary if requested == PermissionMode::FullAccess => PermissionMode::FullAccess,
            Self::Summary => PermissionMode::Supervised,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IssueState {
    Open,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IssueStateReason {
    Completed,
    NotPlanned,
    Duplicate,
    Reopened,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueLabel {
    pub name: String,
    pub color: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkedPr {
    pub repo: String,
    pub number: u64,
    pub state: PrState,
    pub is_draft: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SubIssues {
    pub total: u32,
    pub completed: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct IssueRef {
    pub repo: String,
    pub number: u64,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum VerdictKind {
    #[default]
    Approved,
    ChangesRequested,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Verdict {
    pub author: String,
    pub is_bot: bool,
    #[serde(default)]
    pub kind: VerdictKind,
    pub outdated: bool,
    pub submitted_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LatestReview {
    pub author: String,
    pub state: ReviewState,
    pub submitted_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum FollowUp {
    Mentioned,
    Fixed,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PullRequest {
    pub id: PrId,
    pub host: String,
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub is_draft: bool,
    pub state: PrState,
    pub base: String,
    pub head: String,
    pub additions: u32,
    pub deletions: u32,
    pub changed_files: u32,
    pub comments: u32,
    pub review_decision: Option<ReviewDecision>,
    pub checks: Option<ChecksState>,
    pub mergeable: Mergeable,
    pub requested_reviewers: Vec<String>,
    pub assignees: Vec<String>,
    pub latest_reviews: Vec<LatestReview>,
    #[serde(default, alias = "approvals")]
    pub verdicts: Vec<Verdict>,
    pub head_committed_at: DateTime<Utc>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
    pub involvement: Involvement,
    #[serde(default)]
    pub closing_issues: Vec<IssueRef>,
    #[serde(default)]
    pub follow_up: Option<FollowUp>,
}

impl PullRequest {
    pub fn key(&self) -> PrKey {
        PrKey {
            host: self.host.clone(),
            id: self.id.clone(),
        }
    }

    pub fn verdict_by(&self, login: &str) -> Option<&Verdict> {
        self.verdicts
            .iter()
            .find(|verdict| verdict.author.eq_ignore_ascii_case(login))
    }

    pub fn verdicts_by_others<'a>(&'a self, me: &'a str) -> impl Iterator<Item = &'a Verdict> {
        self.verdicts
            .iter()
            .filter(move |verdict| !verdict.author.eq_ignore_ascii_case(me))
    }

    pub fn has_verdict(&self, kind: VerdictKind) -> bool {
        self.verdicts.iter().any(|verdict| verdict.kind == kind)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Issue {
    pub id: PrId,
    pub host: String,
    pub repo: String,
    pub number: u64,
    pub title: String,
    pub url: String,
    pub author: String,
    pub state: IssueState,
    pub state_reason: Option<IssueStateReason>,
    pub issue_type: Option<String>,
    pub labels: Vec<IssueLabel>,
    pub assignees: Vec<String>,
    pub milestone: Option<String>,
    pub comments: u32,
    pub linked_prs: Vec<LinkedPr>,
    pub sub_issues: Option<SubIssues>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub closed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    pub last_mention_at: Option<DateTime<Utc>>,
    pub involvement: Involvement,
}

impl Issue {
    pub fn key(&self) -> PrKey {
        PrKey {
            host: self.host.clone(),
            id: self.id.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures;

    #[test]
    fn pull_request_json_without_closing_issues_deserializes() {
        let mut value = serde_json::to_value(fixtures::pr()).unwrap();
        value.as_object_mut().unwrap().remove("closing_issues");
        value["involvement"] = serde_json::json!({
            "requested": true,
            "assigned": false,
            "authored": false,
            "reviewed": false
        });

        let parsed: PullRequest = serde_json::from_value(value).unwrap();

        assert!(parsed.closing_issues.is_empty());
        assert!(parsed.involvement.requested);
    }

    #[test]
    fn pull_request_json_without_follow_up_deserializes() {
        let mut value = serde_json::to_value(fixtures::pr()).unwrap();
        value.as_object_mut().unwrap().remove("follow_up");

        let parsed: PullRequest = serde_json::from_value(value).unwrap();

        assert_eq!(parsed.follow_up, None);
    }

    fn verdict(author: &str, kind: VerdictKind) -> Verdict {
        Verdict {
            author: author.into(),
            is_bot: false,
            kind,
            outdated: false,
            submitted_at: fixtures::days_ago(1),
        }
    }

    fn pr_with_verdicts(verdicts: &[(&str, VerdictKind)]) -> PullRequest {
        PullRequest {
            verdicts: verdicts
                .iter()
                .map(|(author, kind)| verdict(author, *kind))
                .collect(),
            ..fixtures::pr()
        }
    }

    #[test]
    fn pull_request_json_with_legacy_approvals_deserializes_as_approved_verdicts() {
        let mut value = serde_json::to_value(fixtures::pr()).unwrap();
        let object = value.as_object_mut().unwrap();
        object.remove("verdicts");
        object.insert(
            "approvals".into(),
            serde_json::json!([{
                "author": "ana",
                "is_bot": false,
                "outdated": true,
                "submitted_at": fixtures::days_ago(1)
            }]),
        );

        let parsed: PullRequest = serde_json::from_value(value).unwrap();

        assert_eq!(
            parsed.verdicts,
            vec![Verdict {
                outdated: true,
                ..verdict("ana", VerdictKind::Approved)
            }]
        );
    }

    #[test]
    fn verdict_by_matches_the_author_ignoring_case() {
        let pr = pr_with_verdicts(&[
            ("Ana", VerdictKind::Approved),
            ("bia", VerdictKind::ChangesRequested),
        ]);
        let cases = [
            ("Ana", Some("Ana")),
            ("ANA", Some("Ana")),
            ("Bia", Some("bia")),
            ("caio", None),
        ];
        for (login, expected) in cases {
            let found = pr.verdict_by(login).map(|found| found.author.as_str());
            assert_eq!(found, expected, "{login}");
        }
    }

    #[test]
    fn verdicts_by_others_excludes_me_ignoring_case() {
        let pr = pr_with_verdicts(&[
            ("Ana", VerdictKind::Approved),
            ("bia", VerdictKind::ChangesRequested),
        ]);
        let cases: [(&str, &[&str]); 3] = [
            ("ana", &["bia"]),
            ("BIA", &["Ana"]),
            ("caio", &["Ana", "bia"]),
        ];
        for (me, expected) in cases {
            let others: Vec<&str> = pr
                .verdicts_by_others(me)
                .map(|found| found.author.as_str())
                .collect();
            assert_eq!(others, expected, "{me}");
        }
    }

    #[test]
    fn has_verdict_looks_for_the_kind() {
        use VerdictKind::{Approved, ChangesRequested};
        let cases = [
            (vec![], false, false),
            (vec![("ana", Approved)], true, false),
            (vec![("ana", ChangesRequested)], false, true),
            (
                vec![("ana", Approved), ("bia", ChangesRequested)],
                true,
                true,
            ),
        ];
        for (verdicts, approved, changes_requested) in cases {
            let pr = pr_with_verdicts(&verdicts);
            assert_eq!(pr.has_verdict(Approved), approved, "{verdicts:?}");
            assert_eq!(
                pr.has_verdict(ChangesRequested),
                changes_requested,
                "{verdicts:?}"
            );
        }
    }

    #[test]
    fn involvement_json_without_new_fields_deserializes() {
        let parsed: Involvement = serde_json::from_str(
            r#"{"requested":false,"assigned":true,"authored":false,"reviewed":false}"#,
        )
        .unwrap();

        assert!(parsed.assigned);
        assert!(!parsed.mentioned);
        assert!(!parsed.commented);
    }

    #[test]
    fn issue_round_trips_through_json() {
        let issue = fixtures::issue();

        let json = serde_json::to_string(&issue).unwrap();
        let parsed: Issue = serde_json::from_str(&json).unwrap();

        assert_eq!(parsed, issue);
    }

    #[test]
    fn issue_json_without_last_mention_at_deserializes() {
        let mut value = serde_json::to_value(fixtures::issue()).unwrap();
        value.as_object_mut().unwrap().remove("last_mention_at");

        let parsed: Issue = serde_json::from_value(value).unwrap();

        assert_eq!(parsed.last_mention_at, None);
    }

    #[test]
    fn session_kind_as_str_matches_persisted_values() {
        assert_eq!(SessionKind::Review.as_str(), "review");
        assert_eq!(SessionKind::Plan.as_str(), "plan");
        assert_eq!(SessionKind::Summary.as_str(), "summary");
    }

    #[test]
    fn only_plan_and_summary_sessions_are_read_only() {
        assert!(!SessionKind::Review.is_read_only());
        assert!(SessionKind::Plan.is_read_only());
        assert!(SessionKind::Summary.is_read_only());
    }

    #[test]
    fn pinned_mode_keeps_full_access_only_for_review_and_summary() {
        use PermissionMode::{AcceptEdits, FullAccess, Supervised};
        for mode in [Supervised, AcceptEdits, FullAccess] {
            assert_eq!(SessionKind::Review.pinned_mode(mode), mode);
            assert_eq!(SessionKind::Plan.pinned_mode(mode), Supervised);
        }
        assert_eq!(SessionKind::Summary.pinned_mode(Supervised), Supervised);
        assert_eq!(SessionKind::Summary.pinned_mode(AcceptEdits), Supervised);
        assert_eq!(SessionKind::Summary.pinned_mode(FullAccess), FullAccess);
    }
}

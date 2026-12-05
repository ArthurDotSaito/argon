use std::collections::BTreeMap;
use std::path::PathBuf;

use argon_agents::SavedFinding;
use argon_core::{DraftComment, DraftSource, Finding, PrKey, PrRef, ReviewMember, Severity};
use argon_store::{FindingState, StoredFinding};

const SUGGESTION_FENCE: &str = "```";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FindingEntry {
    pub finding: Finding,
    pub state: FindingState,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SeverityCounts {
    pub high: usize,
    pub medium: usize,
    pub low: usize,
}

impl SeverityCounts {
    pub fn tally<'a>(findings: impl IntoIterator<Item = (&'a Finding, FindingState)>) -> Self {
        let mut counts = Self::default();
        for (finding, state) in findings {
            if state == FindingState::Ignored {
                continue;
            }
            match finding.severity {
                Severity::High => counts.high += 1,
                Severity::Medium => counts.medium += 1,
                Severity::Low => counts.low += 1,
            }
        }
        counts
    }

    pub fn total(&self) -> usize {
        self.high + self.medium + self.low
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FindingSet {
    entries: BTreeMap<i64, FindingEntry>,
}

impl FindingSet {
    pub fn insert_saved(&mut self, saved: &[SavedFinding]) {
        for item in saved {
            self.entries.entry(item.id).or_insert_with(|| FindingEntry {
                finding: item.finding.clone(),
                state: FindingState::New,
            });
        }
    }

    pub fn merge_stored(&mut self, stored: Vec<StoredFinding>) {
        for item in stored {
            self.entries.insert(
                item.id,
                FindingEntry {
                    finding: item.finding,
                    state: item.state,
                },
            );
        }
    }

    pub fn targets(&self) -> impl Iterator<Item = &PrRef> {
        self.entries
            .values()
            .filter_map(|entry| entry.finding.target.as_ref())
    }

    pub fn entries(&self) -> impl Iterator<Item = (i64, &FindingEntry)> {
        self.entries.iter().map(|(id, entry)| (*id, entry))
    }

    pub fn get(&self, id: i64) -> Option<&FindingEntry> {
        self.entries.get(&id)
    }

    pub fn set_state(&mut self, id: i64, state: FindingState) {
        if let Some(entry) = self.entries.get_mut(&id) {
            entry.state = state;
        }
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn counts(&self) -> SeverityCounts {
        SeverityCounts::tally(
            self.entries
                .values()
                .map(|entry| (&entry.finding, entry.state)),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DestinationGroup {
    pub target: Option<PrRef>,
    pub ids: Vec<i64>,
}

impl DestinationGroup {
    pub fn is_headed(groups: &[DestinationGroup]) -> bool {
        groups.len() > 1 || groups.iter().any(|group| group.target.is_some())
    }
}

fn other_than_origin<'a>(target: Option<&'a PrRef>, origin: Option<&PrRef>) -> Option<&'a PrRef> {
    target.filter(|target| Some(*target) != origin)
}

pub fn group_by_destination(
    entries: &[(i64, Option<&PrRef>)],
    origin: Option<&PrRef>,
    members: &[ReviewMember],
) -> Vec<DestinationGroup> {
    let mut groups: Vec<DestinationGroup> = Vec::new();
    for (id, target) in entries {
        let target = other_than_origin(*target, origin).cloned();
        match groups.iter_mut().find(|group| group.target == target) {
            Some(group) => group.ids.push(*id),
            None => groups.push(DestinationGroup {
                target,
                ids: vec![*id],
            }),
        }
    }
    let rank = |group: &DestinationGroup| match &group.target {
        None => 0,
        Some(target) => members
            .iter()
            .position(|member| member.pr_ref == *target)
            .map_or(members.len() + 1, |position| position + 1),
    };
    groups.sort_by_key(rank);
    groups
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DraftDestination {
    Origin,
    Member {
        pr: PrKey,
        pr_ref: PrRef,
        head_oid: Option<String>,
        worktree: PathBuf,
    },
    Unknown(PrRef),
}

pub fn resolve_destination(
    target: Option<&PrRef>,
    origin: Option<&PrRef>,
    members: &[ReviewMember],
) -> DraftDestination {
    let Some(target) = other_than_origin(target, origin) else {
        return DraftDestination::Origin;
    };
    match members.iter().find(|member| member.pr_ref == *target) {
        Some(member) => DraftDestination::Member {
            pr: member.pr.clone(),
            pr_ref: member.pr_ref.clone(),
            head_oid: member.head_oid.clone(),
            worktree: member.worktree.clone(),
        },
        None => DraftDestination::Unknown(target.clone()),
    }
}

fn fence_for(code: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for ch in code.chars() {
        run = if ch == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    if longest < SUGGESTION_FENCE.len() {
        SUGGESTION_FENCE.to_owned()
    } else {
        "`".repeat(longest + 1)
    }
}

pub fn draft_body(finding: &Finding) -> String {
    let mut parts = vec![format!("**{}**", finding.title.trim())];
    let body = finding.body.trim();
    if !body.is_empty() {
        parts.push(body.to_owned());
    }
    if let Some(code) = finding
        .suggestion
        .as_deref()
        .map(|code| code.trim_end_matches(['\n', '\r']))
        .filter(|code| !code.trim().is_empty())
    {
        let fence = fence_for(code);
        parts.push(format!("{fence}suggestion\n{code}\n{fence}"));
    }
    parts.join("\n\n")
}

pub fn draft_for(
    finding: &Finding,
    pr: PrKey,
    session_id: &str,
    head_oid: Option<String>,
) -> DraftComment {
    DraftComment {
        id: 0,
        pr,
        path: finding.file.clone(),
        line: finding.line,
        side: finding.side,
        start_line: None,
        start_side: None,
        body: draft_body(finding),
        source: DraftSource::Agent,
        session_id: Some(session_id.to_owned()),
        head_oid,
    }
}

#[cfg(test)]
mod tests {
    use argon_core::Side;

    use super::*;

    fn finding(severity: Severity, suggestion: Option<&str>) -> Finding {
        Finding {
            severity,
            file: "src/slot.ts".into(),
            line: 60,
            side: Side::Right,
            title: " Usa UTC ".into(),
            body: "Compare no fuso da clínica.\n".into(),
            suggestion: suggestion.map(str::to_owned),
            target: None,
        }
    }

    #[test]
    fn body_joins_title_body_and_suggestion() {
        let body = draft_body(&finding(Severity::High, Some("const h = local(d);\n")));
        assert_eq!(
            body,
            "**Usa UTC**\n\nCompare no fuso da clínica.\n\n```suggestion\nconst h = local(d);\n```"
        );
    }

    #[test]
    fn body_skips_empty_parts() {
        let mut item = finding(Severity::Low, Some("  \n"));
        item.body = "  ".into();
        assert_eq!(draft_body(&item), "**Usa UTC**");
    }

    #[test]
    fn suggestion_fence_outgrows_backticks_in_code() {
        let body = draft_body(&finding(Severity::Low, Some("let s = \"```\";")));
        assert!(body.ends_with("````suggestion\nlet s = \"```\";\n````"));
    }

    #[test]
    fn draft_points_at_the_finding_line() {
        let pr = PrKey::new("github.com", "PR_1");
        let draft = draft_for(
            &finding(Severity::Medium, None),
            pr.clone(),
            "sess",
            Some("abc".into()),
        );
        assert_eq!(draft.pr, pr);
        assert_eq!((draft.path.as_str(), draft.line), ("src/slot.ts", 60));
        assert_eq!(draft.side, Side::Right);
        assert_eq!(draft.source, DraftSource::Agent);
        assert_eq!(draft.session_id.as_deref(), Some("sess"));
        assert_eq!(draft.head_oid.as_deref(), Some("abc"));
    }

    fn member(repo: &str, number: u64, head: Option<&str>) -> ReviewMember {
        ReviewMember {
            pr: PrKey::new("github.com", format!("PR_{number}")),
            pr_ref: PrRef::new(repo, number),
            allowed_files: Vec::new(),
            head_oid: head.map(str::to_owned),
            worktree: PathBuf::from("wt"),
        }
    }

    fn members() -> Vec<ReviewMember> {
        vec![
            member("org/api", 2, Some("aaa")),
            member("org/web", 3, None),
        ]
    }

    #[test]
    fn groups_put_the_origin_first_then_members_in_order() {
        let (api, web) = (PrRef::new("org/api", 2), PrRef::new("org/web", 3));
        let entries = [
            (1, Some(&web)),
            (2, None),
            (3, Some(&api)),
            (4, Some(&web)),
            (5, None),
        ];
        let groups = group_by_destination(&entries, Some(&PrRef::new("org/sdk", 1)), &members());
        assert_eq!(
            groups,
            vec![
                DestinationGroup {
                    target: None,
                    ids: vec![2, 5]
                },
                DestinationGroup {
                    target: Some(api),
                    ids: vec![3]
                },
                DestinationGroup {
                    target: Some(web),
                    ids: vec![1, 4]
                },
            ]
        );
        assert!(DestinationGroup::is_headed(&groups));
    }

    #[test]
    fn groups_without_any_target_stay_a_single_unheaded_group() {
        let entries = [(1, None), (2, None)];
        let groups = group_by_destination(&entries, None, &members());
        assert_eq!(
            groups,
            vec![DestinationGroup {
                target: None,
                ids: vec![1, 2]
            }]
        );
        assert!(!DestinationGroup::is_headed(&groups));
        assert!(group_by_destination(&[], None, &members()).is_empty());
    }

    #[test]
    fn target_equal_to_the_origin_counts_as_the_origin() {
        let origin = PrRef::new("org/sdk", 1);
        let groups = group_by_destination(&[(1, Some(&origin)), (2, None)], Some(&origin), &[]);
        assert_eq!(groups.len(), 1);
        assert!(!DestinationGroup::is_headed(&groups));
    }

    #[test]
    fn unknown_targets_go_last() {
        let (api, ghost) = (PrRef::new("org/api", 2), PrRef::new("org/ghost", 9));
        let groups = group_by_destination(&[(1, Some(&ghost)), (2, Some(&api))], None, &members());
        assert_eq!(groups[0].target.as_ref(), Some(&api));
        assert_eq!(groups[1].target.as_ref(), Some(&ghost));
    }

    #[test]
    fn destination_picks_the_member_pr_and_head() {
        let api = PrRef::new("org/api", 2);
        assert_eq!(
            resolve_destination(Some(&api), None, &members()),
            DraftDestination::Member {
                pr: PrKey::new("github.com", "PR_2"),
                pr_ref: api,
                head_oid: Some("aaa".into()),
                worktree: PathBuf::from("wt"),
            }
        );
    }

    #[test]
    fn destination_is_the_origin_without_a_target_or_with_its_own() {
        let origin = PrRef::new("org/sdk", 1);
        assert_eq!(
            resolve_destination(None, Some(&origin), &members()),
            DraftDestination::Origin
        );
        assert_eq!(
            resolve_destination(Some(&origin), Some(&origin), &members()),
            DraftDestination::Origin
        );
    }

    #[test]
    fn destination_outside_the_members_is_unknown() {
        let ghost = PrRef::new("org/ghost", 9);
        assert_eq!(
            resolve_destination(Some(&ghost), None, &members()),
            DraftDestination::Unknown(ghost)
        );
    }

    #[test]
    fn counts_by_severity_ignore_dismissed_findings() {
        let mut set = FindingSet::default();
        set.insert_saved(&[
            SavedFinding {
                id: 1,
                finding: finding(Severity::High, None),
            },
            SavedFinding {
                id: 2,
                finding: finding(Severity::Medium, None),
            },
            SavedFinding {
                id: 3,
                finding: finding(Severity::Medium, None),
            },
            SavedFinding {
                id: 4,
                finding: finding(Severity::Low, None),
            },
        ]);
        set.set_state(3, FindingState::Ignored);
        set.set_state(1, FindingState::Added);
        assert_eq!(
            set.counts(),
            SeverityCounts {
                high: 1,
                medium: 1,
                low: 1
            }
        );
        assert_eq!(set.counts().total(), 3);
    }

    #[test]
    fn stored_state_wins_over_fresh_event() {
        let mut set = FindingSet::default();
        set.merge_stored(vec![StoredFinding {
            id: 9,
            session_id: "s".into(),
            finding: finding(Severity::High, None),
            state: FindingState::Added,
            target_pr_id: None,
        }]);
        set.insert_saved(&[SavedFinding {
            id: 9,
            finding: finding(Severity::High, None),
        }]);
        assert_eq!(
            set.get(9).map(|entry| entry.state),
            Some(FindingState::Added)
        );
    }
}

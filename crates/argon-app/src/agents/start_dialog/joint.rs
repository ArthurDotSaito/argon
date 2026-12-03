use argon_core::{MAX_JOINT_PRS, MemberContext, PrRef, PrState, PullRequest};

use crate::agents::labels;
use crate::pr::related::{RelatedOrigin, RelatedPr};

pub const MAX_CHECKED: usize = MAX_JOINT_PRS - 1;

#[derive(Debug, Clone, PartialEq)]
pub struct JointCandidate {
    pub pr: PullRequest,
    pub origin: RelatedOrigin,
    pub checked: bool,
}

pub fn default_checked(origin: RelatedOrigin) -> bool {
    match origin {
        RelatedOrigin::Manual | RelatedOrigin::Body => true,
        RelatedOrigin::Cited => false,
    }
}

fn pr_ref(pr: &PullRequest) -> PrRef {
    PrRef::new(&pr.repo, pr.number)
}

pub fn checked_count(candidates: &[JointCandidate]) -> usize {
    candidates
        .iter()
        .filter(|candidate| candidate.checked)
        .count()
}

pub fn candidates_of(own: &PullRequest, related: &[RelatedPr]) -> Vec<JointCandidate> {
    let own_ref = pr_ref(own);
    let mut seen = vec![own_ref];
    let mut candidates = Vec::new();
    for row in related {
        let target = pr_ref(&row.pr);
        let eligible = row.pr.state == PrState::Open
            && row.pr.host.eq_ignore_ascii_case(&own.host)
            && !seen.contains(&target);
        if !eligible {
            continue;
        }
        seen.push(target);
        let within_limit = checked_count(&candidates) < MAX_CHECKED;
        candidates.push(JointCandidate {
            pr: row.pr.clone(),
            origin: row.origin,
            checked: default_checked(row.origin) && within_limit,
        });
    }
    candidates
}

pub fn can_check(candidates: &[JointCandidate], index: usize) -> bool {
    candidates
        .get(index)
        .is_some_and(|candidate| candidate.checked || checked_count(candidates) < MAX_CHECKED)
}

pub fn set_checked(candidates: &mut [JointCandidate], index: usize, checked: bool) {
    if checked && !can_check(candidates, index) {
        return;
    }
    if let Some(candidate) = candidates.get_mut(index) {
        candidate.checked = checked;
    }
}

pub fn selection(candidates: &[JointCandidate], supports_joint: bool) -> Vec<PullRequest> {
    if !supports_joint {
        return Vec::new();
    }
    candidates
        .iter()
        .filter(|candidate| candidate.checked)
        .map(|candidate| candidate.pr.clone())
        .collect()
}

pub fn preview_members(selected: &[PullRequest]) -> Vec<MemberContext> {
    selected
        .iter()
        .map(|pr| MemberContext {
            repo: pr.repo.clone(),
            number: pr.number,
            url: pr.url.clone(),
            title: pr.title.clone(),
            body: labels::JOINT_PREVIEW_PENDING.to_owned(),
            base: pr.base.clone(),
            head: pr.head.clone(),
            head_sha: labels::JOINT_PREVIEW_PENDING.to_owned(),
            worktree: labels::JOINT_PREVIEW_PENDING.to_owned(),
            diff_file: labels::JOINT_PREVIEW_PENDING.to_owned(),
            before_dir: labels::JOINT_PREVIEW_PENDING.to_owned(),
            error: None,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use argon_core::{PrId, fixtures};

    use super::*;

    fn own() -> PullRequest {
        fixtures::pr()
    }

    fn pr(repo: &str, number: u64) -> PullRequest {
        PullRequest {
            id: PrId(format!("PR_{repo}_{number}")),
            repo: repo.into(),
            number,
            ..fixtures::pr()
        }
    }

    fn row(pr: PullRequest, origin: RelatedOrigin) -> RelatedPr {
        RelatedPr {
            pr,
            origin,
            manual: origin == RelatedOrigin::Manual,
        }
    }

    fn numbers(candidates: &[JointCandidate]) -> Vec<(u64, bool)> {
        candidates
            .iter()
            .map(|candidate| (candidate.pr.number, candidate.checked))
            .collect()
    }

    #[test]
    fn manual_and_body_start_checked_and_cited_does_not() {
        assert!(default_checked(RelatedOrigin::Manual));
        assert!(default_checked(RelatedOrigin::Body));
        assert!(!default_checked(RelatedOrigin::Cited));
    }

    #[test]
    fn defaults_beyond_the_limit_start_unchecked() {
        let related: Vec<RelatedPr> = (10..16)
            .map(|number| row(pr("acme/api", number), RelatedOrigin::Body))
            .collect();
        let candidates = candidates_of(&own(), &related);
        assert_eq!(checked_count(&candidates), MAX_CHECKED);
        assert_eq!(
            numbers(&candidates),
            [
                (10, true),
                (11, true),
                (12, true),
                (13, true),
                (14, false),
                (15, false)
            ]
        );
    }

    #[test]
    fn reaching_the_limit_blocks_checking_more_but_never_unchecking() {
        let related: Vec<RelatedPr> = (10..16)
            .map(|number| row(pr("acme/api", number), RelatedOrigin::Body))
            .collect();
        let mut candidates = candidates_of(&own(), &related);
        assert!(!can_check(&candidates, 4));
        set_checked(&mut candidates, 4, true);
        assert!(!candidates[4].checked);
        assert!(can_check(&candidates, 0));
        set_checked(&mut candidates, 0, false);
        assert!(can_check(&candidates, 4));
        set_checked(&mut candidates, 4, true);
        assert!(candidates[4].checked);
        assert_eq!(checked_count(&candidates), MAX_CHECKED);
    }

    #[test]
    fn only_open_same_host_others_without_repeats_are_candidates() {
        let mut closed = pr("acme/api", 11);
        closed.state = PrState::Closed;
        let mut merged = pr("acme/api", 12);
        merged.state = PrState::Merged;
        let mut other_host = pr("acme/api", 13);
        other_host.host = "ghe.acme.io".into();
        let mut same_host_cased = pr("acme/api", 14);
        same_host_cased.host = own().host.to_uppercase();
        let related = vec![
            row(own(), RelatedOrigin::Manual),
            row(closed, RelatedOrigin::Manual),
            row(merged, RelatedOrigin::Body),
            row(other_host, RelatedOrigin::Body),
            row(pr("acme/api", 10), RelatedOrigin::Manual),
            row(pr("ACME/api", 10), RelatedOrigin::Cited),
            row(same_host_cased, RelatedOrigin::Cited),
        ];
        let candidates = candidates_of(&own(), &related);
        assert_eq!(numbers(&candidates), [(10, true), (14, false)]);
    }

    #[test]
    fn a_template_without_joint_support_selects_nothing() {
        let related = vec![row(pr("acme/api", 10), RelatedOrigin::Manual)];
        let candidates = candidates_of(&own(), &related);
        assert_eq!(selection(&candidates, true).len(), 1);
        assert!(selection(&candidates, false).is_empty());
    }

    #[test]
    fn preview_members_mirror_the_selected_prs_without_network_data() {
        let members = preview_members(&[pr("acme/api", 10)]);
        assert_eq!(members.len(), 1);
        assert_eq!(members[0].repo, "acme/api");
        assert_eq!(members[0].number, 10);
        assert_eq!(members[0].error, None);
        assert_eq!(members[0].worktree, labels::JOINT_PREVIEW_PENDING);
    }
}

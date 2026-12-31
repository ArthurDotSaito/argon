use argon_core::{PullRequest, VerdictKind};

use super::InboxView;
use super::filter::{self, KindFilter};
use super::items::Subject;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ApprovalFilter {
    #[default]
    All,
    Approved,
    NotApproved,
    By(String),
}

impl ApprovalFilter {
    pub fn passes(&self, subject: &Subject) -> bool {
        if *self == Self::All {
            return true;
        }
        let Some(pr) = subject.as_pr() else {
            return false;
        };
        match self {
            Self::All => true,
            Self::Approved => pr.has_verdict(VerdictKind::Approved),
            Self::NotApproved => !pr.has_verdict(VerdictKind::Approved),
            Self::By(login) => pr
                .verdict_by(login)
                .is_some_and(|verdict| verdict.kind == VerdictKind::Approved),
        }
    }
}

pub fn applies_to(view: InboxView, kind: KindFilter) -> bool {
    filter::shown_kinds(view, kind) != KindFilter::Issues
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approver {
    pub login: String,
    pub is_bot: bool,
    pub is_me: bool,
    pub count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ApprovalSummary {
    pub approved: usize,
    pub not_approved: usize,
    pub approvers: Vec<Approver>,
}

pub fn summarize<'a>(prs: impl Iterator<Item = (&'a PullRequest, &'a str)>) -> ApprovalSummary {
    let mut summary = ApprovalSummary::default();
    for (pr, me) in prs {
        if !pr.has_verdict(VerdictKind::Approved) {
            summary.not_approved += 1;
            continue;
        }
        summary.approved += 1;
        for approval in pr
            .verdicts
            .iter()
            .filter(|verdict| verdict.kind == VerdictKind::Approved)
        {
            let is_me = approval.author.eq_ignore_ascii_case(me);
            match summary
                .approvers
                .iter_mut()
                .find(|known| known.login.eq_ignore_ascii_case(&approval.author))
            {
                Some(known) => {
                    known.count += 1;
                    known.is_me |= is_me;
                }
                None => summary.approvers.push(Approver {
                    login: approval.author.clone(),
                    is_bot: approval.is_bot,
                    is_me,
                    count: 1,
                }),
            }
        }
    }
    summary.approvers.sort_by(|a, b| {
        (a.is_bot, !a.is_me)
            .cmp(&(b.is_bot, !b.is_me))
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.login.to_lowercase().cmp(&b.login.to_lowercase()))
    });
    summary
}

#[cfg(test)]
mod tests {
    use argon_core::Verdict;
    use argon_core::fixtures::{ME, days_ago, issue, pr};

    use super::*;

    fn approved_by(logins: &[&str]) -> PullRequest {
        PullRequest {
            verdicts: logins
                .iter()
                .map(|login| Verdict {
                    author: login.to_string(),
                    is_bot: *login == "robot",
                    kind: VerdictKind::Approved,
                    outdated: false,
                    submitted_at: days_ago(1),
                })
                .collect(),
            ..pr()
        }
    }

    #[test]
    fn filters_split_pull_requests_by_approval() {
        let by = |login: &str| ApprovalFilter::By(login.into());
        let cases = [
            (ApprovalFilter::All, [true, true, true]),
            (ApprovalFilter::Approved, [false, true, true]),
            (ApprovalFilter::NotApproved, [true, false, false]),
            (by("ana"), [false, true, false]),
            (by("ANA"), [false, true, false]),
            (by("robot"), [false, true, true]),
            (by("nobody"), [false, false, false]),
        ];
        let subjects = [
            approved_by(&[]),
            approved_by(&["Ana", "robot"]),
            approved_by(&["robot"]),
        ]
        .map(Subject::Pr);
        for (filter, expected) in cases {
            let passed = subjects.each_ref().map(|subject| filter.passes(subject));
            assert_eq!(passed, expected, "{filter:?}");
        }
    }

    #[test]
    fn issues_pass_only_without_an_approval_filter() {
        let subject = Subject::Issue(issue());
        assert!(ApprovalFilter::All.passes(&subject));
        for filter in [
            ApprovalFilter::Approved,
            ApprovalFilter::NotApproved,
            ApprovalFilter::By("ana".into()),
        ] {
            assert!(!filter.passes(&subject), "{filter:?}");
        }
    }

    #[test]
    fn applies_wherever_pull_requests_are_listed() {
        for view in InboxView::ALL {
            let issues_only = matches!(
                view,
                InboxView::IssuesAssigned
                    | InboxView::IssuesMentioned
                    | InboxView::IssuesAuthored
                    | InboxView::IssuesParticipating
            );
            assert_eq!(applies_to(view, KindFilter::All), !issues_only, "{view:?}");
        }
        assert!(applies_to(InboxView::NeedsYou, KindFilter::Prs));
        assert!(!applies_to(InboxView::NeedsYou, KindFilter::Issues));
    }

    #[test]
    fn summary_counts_and_orders_approvers() {
        let prs = [
            approved_by(&[]),
            approved_by(&["robot", "bia"]),
            approved_by(&["robot", "Caio"]),
            approved_by(&["robot", "caio", "Me"]),
            approved_by(&["ana"]),
        ];
        let summary = summarize(prs.iter().map(|pr| (pr, ME)));
        assert_eq!((summary.approved, summary.not_approved), (4, 1));
        let approvers: Vec<_> = summary
            .approvers
            .iter()
            .map(|entry| (entry.login.as_str(), entry.count, entry.is_me, entry.is_bot))
            .collect();
        assert_eq!(
            approvers,
            vec![
                ("Me", 1, true, false),
                ("Caio", 2, false, false),
                ("ana", 1, false, false),
                ("bia", 1, false, false),
                ("robot", 3, false, true),
            ]
        );
    }
}

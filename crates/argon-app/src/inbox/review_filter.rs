use argon_core::{PullRequest, VerdictKind};

use super::InboxView;
use super::filter::{self, KindFilter};
use super::items::Subject;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ReviewFilter {
    #[default]
    All,
    Unreviewed,
    Reviewed,
    ChangesRequested,
    Approved,
    By(String),
}

impl ReviewFilter {
    pub fn passes(&self, subject: &Subject, viewer: &str) -> bool {
        if *self == Self::All {
            return true;
        }
        let Some(pr) = subject.as_pr() else {
            return false;
        };
        match self {
            Self::All => true,
            Self::Unreviewed => !reviewed_by_others(pr, viewer),
            Self::Reviewed => reviewed_by_others(pr, viewer),
            Self::ChangesRequested => pr.has_verdict(VerdictKind::ChangesRequested),
            Self::Approved => pr.has_verdict(VerdictKind::Approved),
            Self::By(login) => pr.verdict_by(login).is_some(),
        }
    }
}

fn reviewed_by_others(pr: &PullRequest, viewer: &str) -> bool {
    pr.verdicts_by_others(viewer).next().is_some()
}

pub fn applies_to(view: InboxView, kind: KindFilter) -> bool {
    filter::shown_kinds(view, kind) != KindFilter::Issues
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reviewer {
    pub login: String,
    pub is_bot: bool,
    pub is_me: bool,
    pub count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ReviewSummary {
    pub unreviewed: usize,
    pub reviewed: usize,
    pub changes_requested: usize,
    pub approved: usize,
    pub reviewers: Vec<Reviewer>,
}

pub fn summarize<'a>(prs: impl Iterator<Item = (&'a PullRequest, &'a str)>) -> ReviewSummary {
    let mut summary = ReviewSummary::default();
    for (pr, me) in prs {
        if reviewed_by_others(pr, me) {
            summary.reviewed += 1;
        } else {
            summary.unreviewed += 1;
        }
        summary.changes_requested += usize::from(pr.has_verdict(VerdictKind::ChangesRequested));
        summary.approved += usize::from(pr.has_verdict(VerdictKind::Approved));
        let mut counted: Vec<&str> = Vec::new();
        for verdict in &pr.verdicts {
            if counted
                .iter()
                .any(|login| login.eq_ignore_ascii_case(&verdict.author))
            {
                continue;
            }
            counted.push(&verdict.author);
            let is_me = verdict.author.eq_ignore_ascii_case(me);
            match summary
                .reviewers
                .iter_mut()
                .find(|known| known.login.eq_ignore_ascii_case(&verdict.author))
            {
                Some(known) => {
                    known.count += 1;
                    known.is_me |= is_me;
                }
                None => summary.reviewers.push(Reviewer {
                    login: verdict.author.clone(),
                    is_bot: verdict.is_bot,
                    is_me,
                    count: 1,
                }),
            }
        }
    }
    summary.reviewers.sort_by(|a, b| {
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

    use super::VerdictKind::{Approved, ChangesRequested};
    use super::*;

    fn with_verdicts(verdicts: &[(&str, VerdictKind)]) -> PullRequest {
        PullRequest {
            verdicts: verdicts
                .iter()
                .map(|&(login, kind)| Verdict {
                    author: login.to_string(),
                    is_bot: login == "robot",
                    kind,
                    outdated: false,
                    submitted_at: days_ago(1),
                })
                .collect(),
            ..pr()
        }
    }

    #[test]
    fn filters_split_pull_requests_by_review() {
        let by = |login: &str| ReviewFilter::By(login.into());
        let cases = [
            (ReviewFilter::All, [true, true, true, true, true]),
            (ReviewFilter::Unreviewed, [true, true, false, false, false]),
            (ReviewFilter::Reviewed, [false, false, true, true, true]),
            (
                ReviewFilter::ChangesRequested,
                [false, false, false, true, false],
            ),
            (ReviewFilter::Approved, [false, true, true, false, true]),
            (by("ana"), [false, false, true, false, false]),
            (by("ANA"), [false, false, true, false, false]),
            (by("Bia"), [false, false, false, true, false]),
            (by("robot"), [false, false, false, false, true]),
            (by("nobody"), [false, false, false, false, false]),
        ];
        let subjects = [
            with_verdicts(&[]),
            with_verdicts(&[(ME, Approved)]),
            with_verdicts(&[("Ana", Approved)]),
            with_verdicts(&[("bia", ChangesRequested)]),
            with_verdicts(&[("robot", Approved)]),
        ]
        .map(Subject::Pr);
        for (filter, expected) in cases {
            let passed = subjects
                .each_ref()
                .map(|subject| filter.passes(subject, ME));
            assert_eq!(passed, expected, "{filter:?}");
        }
    }

    #[test]
    fn issues_pass_only_without_a_review_filter() {
        let subject = Subject::Issue(issue());
        assert!(ReviewFilter::All.passes(&subject, ME));
        for filter in [
            ReviewFilter::Unreviewed,
            ReviewFilter::Reviewed,
            ReviewFilter::ChangesRequested,
            ReviewFilter::Approved,
            ReviewFilter::By("ana".into()),
        ] {
            assert!(!filter.passes(&subject, ME), "{filter:?}");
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
    fn summary_counts_and_orders_reviewers() {
        let prs = [
            with_verdicts(&[]),
            with_verdicts(&[("robot", Approved), ("bia", ChangesRequested)]),
            with_verdicts(&[("robot", Approved), ("Caio", ChangesRequested)]),
            with_verdicts(&[
                ("robot", ChangesRequested),
                ("caio", Approved),
                ("Me", Approved),
            ]),
            with_verdicts(&[("ana", Approved), ("Ana", ChangesRequested)]),
            with_verdicts(&[("Me", ChangesRequested)]),
        ];
        let summary = summarize(prs.iter().map(|pr| (pr, ME)));
        assert_eq!((summary.unreviewed, summary.reviewed), (2, 4));
        assert_eq!((summary.changes_requested, summary.approved), (5, 4));
        let reviewers: Vec<_> = summary
            .reviewers
            .iter()
            .map(|entry| (entry.login.as_str(), entry.count, entry.is_me, entry.is_bot))
            .collect();
        assert_eq!(
            reviewers,
            vec![
                ("Me", 2, true, false),
                ("Caio", 2, false, false),
                ("ana", 1, false, false),
                ("bia", 1, false, false),
                ("robot", 3, false, true),
            ]
        );
    }
}

use chrono::{DateTime, Utc};

use crate::mention::mentions_login;
use crate::model::{FollowUp, PullRequest, ReviewState};
use crate::views::{is_mine, is_open};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubmittedReview {
    pub state: ReviewState,
    pub submitted_at: DateTime<Utc>,
    pub commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorRemark {
    pub at: DateTime<Utc>,
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReviewHistory {
    pub head: String,
    pub my_reviews: Vec<SubmittedReview>,
    pub author_remarks: Vec<AuthorRemark>,
}

pub fn is_follow_up_candidate(pr: &PullRequest, me: &str) -> bool {
    is_open(pr) && !is_mine(pr, me) && pr.involvement.reviewed && !pr.involvement.requested
}

pub fn follow_up(history: &ReviewHistory, me: &str) -> Option<FollowUp> {
    let last = history
        .my_reviews
        .iter()
        .max_by_key(|review| review.submitted_at)?;
    let mut remarks = history
        .author_remarks
        .iter()
        .filter(|remark| remark.at > last.submitted_at)
        .peekable();
    remarks.peek()?;
    if remarks.any(|remark| mentions_login(&remark.body, me)) {
        return Some(FollowUp::Mentioned);
    }
    let pushed = last.commit.as_deref() != Some(history.head.as_str());
    (pushed && asked_for_changes(&history.my_reviews)).then_some(FollowUp::Fixed)
}

fn asked_for_changes(reviews: &[SubmittedReview]) -> bool {
    reviews
        .iter()
        .filter(|review| review.state != ReviewState::Commented)
        .max_by_key(|review| review.submitted_at)
        .is_some_and(|review| review.state == ReviewState::ChangesRequested)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fixtures::{ME, days_ago, mine, pr};
    use crate::model::{Involvement, PrState};

    const HEAD: &str = "new";

    type Case = (
        &'static str,
        Vec<SubmittedReview>,
        Vec<AuthorRemark>,
        Option<FollowUp>,
    );

    fn reviewed(state: ReviewState, days: i64, commit: Option<&str>) -> SubmittedReview {
        SubmittedReview {
            state,
            submitted_at: days_ago(days),
            commit: commit.map(str::to_string),
        }
    }

    fn remark(days: i64, body: &str) -> AuthorRemark {
        AuthorRemark {
            at: days_ago(days),
            body: body.into(),
        }
    }

    #[test]
    fn follow_up_follows_the_rule() {
        use ReviewState::{Approved, ChangesRequested, Commented, Dismissed};
        let asked = || reviewed(ChangesRequested, 3, Some("old"));
        let cases: Vec<Case> = vec![
            ("never reviewed", vec![], vec![remark(1, "@me")], None),
            (
                "mention after changes requested",
                vec![asked()],
                vec![remark(1, "@me pode olhar de novo?")],
                Some(FollowUp::Mentioned),
            ),
            (
                "mention after an approval without a new commit",
                vec![reviewed(Approved, 3, Some(HEAD))],
                vec![remark(1, "@Me mais uma coisa")],
                Some(FollowUp::Mentioned),
            ),
            (
                "an older mention still counts after a later plain comment",
                vec![asked()],
                vec![remark(2, "@me pronto"), remark(1, "ajustei o texto")],
                Some(FollowUp::Mentioned),
            ),
            (
                "mention before the review",
                vec![asked()],
                vec![remark(4, "@me")],
                None,
            ),
            (
                "mention exactly at the review",
                vec![asked()],
                vec![remark(3, "@me")],
                None,
            ),
            (
                "plain comment with a new commit",
                vec![asked()],
                vec![remark(1, "corrigido")],
                Some(FollowUp::Fixed),
            ),
            (
                "plain comment without a new commit",
                vec![reviewed(ChangesRequested, 3, Some(HEAD))],
                vec![remark(1, "não concordo")],
                None,
            ),
            ("new commit without a comment", vec![asked()], vec![], None),
            (
                "reviewed commit gone after a force push",
                vec![reviewed(ChangesRequested, 3, None)],
                vec![remark(1, "rebase feito")],
                Some(FollowUp::Fixed),
            ),
            (
                "plain comment and new commit after an approval",
                vec![reviewed(Approved, 3, Some("old"))],
                vec![remark(1, "merge da master")],
                None,
            ),
            (
                "my later comment keeps the changes request but moves the floor",
                vec![asked(), reviewed(Commented, 2, Some("old"))],
                vec![remark(1, "corrigido")],
                Some(FollowUp::Fixed),
            ),
            (
                "answered before my later comment",
                vec![asked(), reviewed(Commented, 1, Some("old"))],
                vec![remark(2, "@me corrigido")],
                None,
            ),
            (
                "only commented",
                vec![reviewed(Commented, 3, Some("old"))],
                vec![remark(1, "corrigido")],
                None,
            ),
            (
                "changes request dismissed",
                vec![reviewed(Dismissed, 3, Some("old"))],
                vec![remark(1, "corrigido")],
                None,
            ),
            (
                "approval supersedes the changes request",
                vec![reviewed(Approved, 2, Some("old")), asked()],
                vec![remark(1, "corrigido")],
                None,
            ),
        ];

        for (name, my_reviews, author_remarks, expected) in cases {
            let history = ReviewHistory {
                head: HEAD.into(),
                my_reviews,
                author_remarks,
            };
            assert_eq!(follow_up(&history, ME), expected, "{name}");
        }
    }

    #[test]
    fn only_open_reviewed_prs_without_a_pending_request_are_candidates() {
        let reviewed = Involvement {
            reviewed: true,
            ..Involvement::default()
        };
        let cases = [
            (
                "reviewed",
                PullRequest {
                    involvement: reviewed,
                    ..pr()
                },
                true,
            ),
            ("never reviewed", pr(), false),
            (
                "review already requested again",
                PullRequest {
                    involvement: Involvement {
                        requested: true,
                        ..reviewed
                    },
                    ..pr()
                },
                false,
            ),
            (
                "mine",
                PullRequest {
                    involvement: reviewed,
                    ..mine()
                },
                false,
            ),
            (
                "merged",
                PullRequest {
                    state: PrState::Merged,
                    involvement: reviewed,
                    ..pr()
                },
                false,
            ),
        ];
        for (name, pr, expected) in cases {
            assert_eq!(is_follow_up_candidate(&pr, ME), expected, "{name}");
        }
    }
}

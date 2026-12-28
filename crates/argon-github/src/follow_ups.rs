use std::collections::HashMap;

use argon_core::{AuthorRemark, FollowUp, ReviewHistory, ReviewState, SubmittedReview, follow_up};
use chrono::{DateTime, Utc};
use futures::stream::{self, StreamExt, TryStreamExt};
use serde::Deserialize;
use serde_json::json;

use crate::client::GithubClient;
use crate::convert::review_state;
use crate::detail_wire::{Lenient, PagedConnection};
use crate::error::Result;
use crate::wire::{Actor, WireReviewState, null_as_default};

const FOLLOW_UPS_QUERY: &str = include_str!("../queries/review_follow_ups.graphql");
const FOLLOW_UP_CHUNK: usize = 20;
const FOLLOW_UP_CONCURRENCY: usize = 3;

#[derive(Deserialize)]
struct FollowUpsData {
    nodes: Vec<Option<Lenient<WireFollowUpPr>>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireFollowUpPr {
    id: String,
    head_ref_oid: String,
    author: Option<Actor>,
    #[serde(default, deserialize_with = "null_as_default")]
    my_reviews: PagedConnection<WireMyReview>,
    #[serde(default, deserialize_with = "null_as_default")]
    comments: PagedConnection<WireComment>,
    #[serde(default, deserialize_with = "null_as_default")]
    reviews: PagedConnection<WireReviewRemark>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireMyReview {
    state: WireReviewState,
    submitted_at: Option<DateTime<Utc>>,
    commit: Option<WireOid>,
}

#[derive(Deserialize)]
struct WireOid {
    oid: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireComment {
    created_at: DateTime<Utc>,
    author: Option<Actor>,
    body: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireReviewRemark {
    submitted_at: Option<DateTime<Utc>>,
    author: Option<Actor>,
    body: String,
    #[serde(default, deserialize_with = "null_as_default")]
    comments: PagedConnection<WireBody>,
}

#[derive(Deserialize)]
struct WireBody {
    body: String,
}

impl GithubClient {
    pub async fn review_follow_ups(
        &self,
        ids: &[String],
        login: &str,
    ) -> Result<HashMap<String, FollowUp>> {
        let chunks: Vec<&[String]> = ids.chunks(FOLLOW_UP_CHUNK).collect();
        let pages: Vec<FollowUpsData> = stream::iter(chunks)
            .map(|chunk| async move {
                self.graphql::<FollowUpsData>(
                    "review_follow_ups",
                    FOLLOW_UPS_QUERY,
                    json!({ "ids": chunk, "login": login }),
                )
                .await
            })
            .buffered(FOLLOW_UP_CONCURRENCY)
            .try_collect()
            .await?;
        Ok(pages
            .into_iter()
            .flat_map(|page| follow_ups(page, login))
            .collect())
    }
}

fn follow_ups(data: FollowUpsData, login: &str) -> HashMap<String, FollowUp> {
    data.nodes
        .into_iter()
        .flatten()
        .filter_map(Lenient::into_inner)
        .filter_map(|wire| {
            let id = wire.id.clone();
            follow_up(&into_history(wire), login).map(|found| (id, found))
        })
        .collect()
}

fn into_history(wire: WireFollowUpPr) -> ReviewHistory {
    let my_reviews = wire
        .my_reviews
        .into_items()
        .into_iter()
        .filter_map(|review| {
            let state = review_state(review.state);
            Some(SubmittedReview {
                state,
                submitted_at: review
                    .submitted_at
                    .filter(|_| state != ReviewState::Pending)?,
                commit: review.commit.map(|commit| commit.oid),
            })
        })
        .collect();
    let Some(author) = wire.author.map(|actor| actor.login) else {
        return ReviewHistory {
            head: wire.head_ref_oid,
            my_reviews,
            author_remarks: Vec::new(),
        };
    };
    let by_author = |actor: &Option<Actor>| {
        actor
            .as_ref()
            .is_some_and(|actor| actor.login.eq_ignore_ascii_case(&author))
    };
    let comments = wire
        .comments
        .into_items()
        .into_iter()
        .filter(|comment| by_author(&comment.author))
        .map(|comment| AuthorRemark {
            at: comment.created_at,
            body: comment.body,
        });
    let replies = wire
        .reviews
        .into_items()
        .into_iter()
        .filter(|review| by_author(&review.author))
        .filter_map(|review| Some((review.submitted_at?, review)))
        .flat_map(|(at, review)| {
            let threads = review
                .comments
                .into_items()
                .into_iter()
                .map(|reply| reply.body);
            std::iter::once(review.body)
                .chain(threads)
                .filter(|body| !body.trim().is_empty())
                .map(move |body| AuthorRemark { at, body })
                .collect::<Vec<_>>()
        });
    ReviewHistory {
        head: wire.head_ref_oid,
        my_reviews,
        author_remarks: comments.chain(replies).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Envelope;

    const NODES: &str = include_str!("../tests/fixtures/review_follow_ups.json");
    const LOGIN: &str = "lfarias";

    fn found() -> HashMap<String, FollowUp> {
        let envelope: Envelope<FollowUpsData> = serde_json::from_str(NODES).unwrap();
        follow_ups(envelope.into_data(Utc::now()).unwrap().data, LOGIN)
    }

    #[test]
    fn author_answers_after_my_review_become_follow_ups() {
        assert_eq!(
            found(),
            HashMap::from([
                ("PR_mentioned_in_comment".to_string(), FollowUp::Mentioned),
                ("PR_mentioned_in_thread".to_string(), FollowUp::Mentioned),
                ("PR_fixed_and_replied".to_string(), FollowUp::Fixed),
            ])
        );
    }

    #[test]
    fn a_draft_review_of_mine_does_not_count_as_submitted() {
        let json = NODES.replace("\"CHANGES_REQUESTED\"", "\"PENDING\"");
        let envelope: Envelope<FollowUpsData> = serde_json::from_str(&json).unwrap();
        let found = follow_ups(envelope.into_data(Utc::now()).unwrap().data, LOGIN);
        assert!(!found.contains_key("PR_fixed_and_replied"));
        assert!(!found.contains_key("PR_mentioned_in_thread"));
    }

    #[test]
    fn query_asks_for_my_reviews_by_login() {
        assert!(FOLLOW_UPS_QUERY.contains("nodes(ids: $ids)"));
        assert!(FOLLOW_UPS_QUERY.contains("myReviews: reviews(last: 10, author: $login)"));
    }
}

use std::collections::{HashMap, HashSet};

use argon_core::{PrId, PrRef, PullRequest};
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::client::GithubClient;
use crate::convert::into_pull_request;
use crate::error::Result;
use crate::wire::{Connection, WirePr};

pub const RELATED_LIMIT: usize = 20;
pub(crate) const ALIAS_PREFIX: &str = "r";

const CROSS_REFERENCES_QUERY: &str = concat!(
    include_str!("../queries/cross_references.graphql"),
    include_str!("../queries/pull_request_fields.graphql")
);
const FIELDS_FRAGMENT: &str = include_str!("../queries/pull_request_fields.graphql");

#[derive(Deserialize)]
#[serde(tag = "__typename")]
enum WireSource {
    PullRequest(Box<WirePr>),
    #[serde(other)]
    Other,
}

impl WireSource {
    fn into_pull_request(self) -> Option<WirePr> {
        match self {
            WireSource::PullRequest(wire) => Some(*wire),
            WireSource::Other => None,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireRepo {
    issue_or_pull_request: Option<WireSource>,
}

#[derive(Deserialize)]
struct RefsData(HashMap<String, Option<WireRepo>>);

#[derive(Deserialize)]
struct CrossData {
    node: Option<WireCrossNode>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WireCrossNode {
    #[serde(default)]
    timeline_items: Connection<WireCrossEvent>,
}

#[derive(Deserialize)]
struct WireCrossEvent {
    source: Option<WireSource>,
}

fn refs_query(refs: &[&PrRef]) -> (String, Value) {
    let mut variables = Map::new();
    let mut declarations = Vec::new();
    let mut aliases = Vec::new();
    for (index, pr_ref) in refs.iter().enumerate() {
        let (owner, name) = pr_ref.repo.split_once('/').unwrap_or((&pr_ref.repo, ""));
        declarations.push(format!(
            "$o{index}: String!, $n{index}: String!, $k{index}: Int!"
        ));
        aliases.push(format!(
            "  {ALIAS_PREFIX}{index}: repository(owner: $o{index}, name: $n{index}) {{ issueOrPullRequest(number: $k{index}) {{ __typename ...PullRequestFields }} }}"
        ));
        variables.insert(format!("o{index}"), json!(owner));
        variables.insert(format!("n{index}"), json!(name));
        variables.insert(format!("k{index}"), json!(pr_ref.number));
    }
    let query = format!(
        "query RelatedPrs({}) {{\n{}\n}}\n{FIELDS_FRAGMENT}",
        declarations.join(", "),
        aliases.join("\n")
    );
    (query, Value::Object(variables))
}

impl GithubClient {
    pub async fn prs_by_ref(&self, refs: &[PrRef]) -> Result<Vec<PullRequest>> {
        let valid: Vec<&PrRef> = refs
            .iter()
            .filter(|pr_ref| (1..=i32::MAX as u64).contains(&pr_ref.number))
            .collect();
        if valid.is_empty() {
            return Ok(Vec::new());
        }
        if valid.len() > RELATED_LIMIT {
            tracing::info!(
                total = valid.len(),
                skipped = valid.len() - RELATED_LIMIT,
                "related references over the limit, ignoring the excess"
            );
        }
        let valid = &valid[..valid.len().min(RELATED_LIMIT)];
        let (query, variables) = refs_query(valid);
        let RefsData(mut data) = self.graphql("related_prs", &query, variables).await?;
        Ok((0..valid.len())
            .filter_map(|index| data.remove(&format!("{ALIAS_PREFIX}{index}")).flatten())
            .filter_map(|repo| repo.issue_or_pull_request?.into_pull_request())
            .map(|wire| into_pull_request(wire, &self.host))
            .collect())
    }

    pub async fn cross_referencing_prs(&self, id: &PrId) -> Result<Vec<PullRequest>> {
        let data: CrossData = self
            .graphql(
                "cross_referencing_prs",
                CROSS_REFERENCES_QUERY,
                json!({ "id": id.0 }),
            )
            .await?;
        let events = data
            .node
            .map(|node| node.timeline_items.into_items())
            .unwrap_or_default();
        let mut seen: HashSet<String> = HashSet::from([id.0.clone()]);
        Ok(events
            .into_iter()
            .rev()
            .filter_map(|event| event.source?.into_pull_request())
            .filter(|wire| seen.insert(wire.id.clone()))
            .map(|wire| into_pull_request(wire, &self.host))
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::test_server::{json_response, serve_requests};

    fn client_for(port: u16) -> GithubClient {
        let mut client = GithubClient::new("github.com", "test-token-not-real".to_string());
        client.graphql_url = format!("http://127.0.0.1:{port}/graphql");
        client
    }

    fn pr_json(id: &str, number: u64) -> String {
        format!(
            r#"{{"__typename":"PullRequest","id":"{id}","number":{number},"title":"PR {number}","url":"https://github.com/acme/web/pull/{number}","isDraft":false,"state":"OPEN","createdAt":"2026-11-01T10:00:00Z","updatedAt":"2026-11-02T10:00:00Z","closedAt":null,"author":{{"login":"ana"}},"repository":{{"nameWithOwner":"acme/web"}},"baseRefName":"main","headRefName":"feat","additions":1,"deletions":1,"changedFiles":1,"reviewDecision":null,"mergeable":"MERGEABLE","comments":{{"totalCount":0}},"reviewRequests":{{"nodes":[]}},"assignees":{{"nodes":[]}},"latestReviews":{{"nodes":[]}},"commits":{{"nodes":[]}},"closingIssuesReferences":{{"nodes":[]}}}}"#
        )
    }

    fn source(id: &str, number: u64) -> String {
        format!(r#"{{"source":{}}}"#, pr_json(id, number))
    }

    fn refs(count: u64) -> Vec<PrRef> {
        (1..=count).map(|n| PrRef::new("acme/web", n)).collect()
    }

    fn numbers(prs: &[PullRequest]) -> Vec<u64> {
        prs.iter().map(|pr| pr.number).collect()
    }

    #[tokio::test]
    async fn prs_by_ref_keeps_only_accessible_pull_requests() {
        let body = format!(
            r#"{{"data":{{"r0":{{"issueOrPullRequest":{}}},"r1":{{"issueOrPullRequest":{{"__typename":"Issue"}}}},"r2":null}},"errors":[{{"type":"NOT_FOUND","path":["r2"],"message":"Could not resolve to a Repository"}}]}}"#,
            pr_json("PR_1", 1)
        );
        let port = serve_requests(move |_| json_response("200 OK", &body)).await;
        let prs = client_for(port).prs_by_ref(&refs(3)).await.unwrap();
        assert_eq!(numbers(&prs), vec![1]);
    }

    #[tokio::test]
    async fn prs_by_ref_keeps_the_order_of_the_refs() {
        let body = format!(
            r#"{{"data":{{"r1":{{"issueOrPullRequest":{}}},"r0":{{"issueOrPullRequest":{}}}}}}}"#,
            pr_json("PR_2", 2),
            pr_json("PR_1", 1)
        );
        let port = serve_requests(move |_| json_response("200 OK", &body)).await;
        let prs = client_for(port).prs_by_ref(&refs(2)).await.unwrap();
        assert_eq!(numbers(&prs), vec![1, 2]);
    }

    #[tokio::test]
    async fn prs_by_ref_sends_at_most_the_limit_of_aliases() {
        let captured = Arc::new(Mutex::new(String::new()));
        let sink = captured.clone();
        let port = serve_requests(move |request| {
            *sink.lock().unwrap() = request.to_string();
            json_response("200 OK", r#"{"data":{}}"#)
        })
        .await;
        client_for(port).prs_by_ref(&refs(25)).await.unwrap();
        let request = captured.lock().unwrap().clone();
        let body: Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let query = body["query"].as_str().unwrap();
        assert_eq!(query.matches(": repository(owner:").count(), RELATED_LIMIT);
        assert!(query.contains("r19: repository"));
        assert!(!query.contains("r20: repository"));
        assert_eq!(body["variables"]["o0"], "acme");
        assert_eq!(body["variables"]["n0"], "web");
        assert_eq!(body["variables"]["k19"], 20);
    }

    #[tokio::test]
    async fn prs_by_ref_skips_numbers_graphql_cannot_represent_before_limiting() {
        let captured = Arc::new(Mutex::new(String::new()));
        let sink = captured.clone();
        let body = format!(
            r#"{{"data":{{"r0":{{"issueOrPullRequest":{}}},"r1":{{"issueOrPullRequest":{}}}}}}}"#,
            pr_json("PR_1", 1),
            pr_json("PR_2", 2)
        );
        let port = serve_requests(move |request| {
            *sink.lock().unwrap() = request.to_string();
            json_response("200 OK", &body)
        })
        .await;
        let list = vec![
            PrRef::new("acme/web", 1),
            PrRef::new("acme/web", 3_000_000_000),
            PrRef::new("acme/web", 0),
            PrRef::new("acme/web", 2),
        ];
        let prs = client_for(port).prs_by_ref(&list).await.unwrap();
        assert_eq!(numbers(&prs), vec![1, 2]);
        let request = captured.lock().unwrap().clone();
        let body: Value = serde_json::from_str(request.split("\r\n\r\n").nth(1).unwrap()).unwrap();
        let query = body["query"].as_str().unwrap();
        assert_eq!(query.matches(": repository(owner:").count(), 2);
        assert_eq!(body["variables"]["k1"], 2);
    }

    #[tokio::test]
    async fn prs_by_ref_ignores_a_number_that_does_not_exist() {
        let body = r#"{"data":{"r0":{"issueOrPullRequest":null}},"errors":[{"type":"NOT_FOUND","path":["r0","issueOrPullRequest"],"message":"Could not resolve to an issue or pull request"}]}"#;
        let port = serve_requests(move |_| json_response("200 OK", body)).await;
        let prs = client_for(port).prs_by_ref(&refs(1)).await.unwrap();
        assert!(prs.is_empty());
    }

    #[tokio::test]
    async fn prs_by_ref_without_refs_makes_no_request() {
        let hits = Arc::new(Mutex::new(0usize));
        let counter = hits.clone();
        let port = serve_requests(move |_| {
            *counter.lock().unwrap() += 1;
            json_response("200 OK", r#"{"data":{}}"#)
        })
        .await;
        let prs = client_for(port).prs_by_ref(&[]).await.unwrap();
        assert!(prs.is_empty());
        assert_eq!(*hits.lock().unwrap(), 0);
    }

    #[tokio::test]
    async fn cross_referencing_prs_skips_issues_itself_and_repeats() {
        let nodes = [
            source("PR_10", 10),
            r#"{"source":{"__typename":"Issue"}}"#.to_string(),
            source("PR_SELF", 5),
            source("PR_11", 11),
            source("PR_10", 10),
        ]
        .join(",");
        let prs = cross_references(&nodes).await;
        assert_eq!(numbers(&prs), vec![10, 11]);
    }

    #[tokio::test]
    async fn cross_referencing_prs_lists_the_most_recent_first() {
        let nodes = [source("PR_10", 10), source("PR_11", 11)].join(",");
        let prs = cross_references(&nodes).await;
        assert_eq!(numbers(&prs), vec![11, 10]);
    }

    async fn cross_references(nodes: &str) -> Vec<PullRequest> {
        let body = format!(
            r#"{{"data":{{"node":{{"number":5,"repository":{{"nameWithOwner":"acme/web"}},"timelineItems":{{"nodes":[{nodes}]}}}}}}}}"#
        );
        let port = serve_requests(move |_| json_response("200 OK", &body)).await;
        client_for(port)
            .cross_referencing_prs(&PrId("PR_SELF".to_string()))
            .await
            .unwrap()
    }
}

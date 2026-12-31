use std::collections::{HashMap, HashSet};

use argon_core::{PullRequest, VerdictKind, ViewSet, classify, is_follow_up_candidate, reason};
use argon_github::{GithubClient, discover_accounts, token_for};
use chrono::Utc;

const CLOSED_WINDOW_DAYS: i64 = 7;

const VIEWS: [(&str, ViewSet); 8] = [
    ("inbox", ViewSet::INBOX),
    ("needs_you", ViewSet::NEEDS_YOU),
    ("re_review", ViewSet::RE_REVIEW),
    ("your_prs", ViewSet::YOUR_PRS),
    ("waiting_on_others", ViewSet::WAITING_ON_OTHERS),
    ("changes_requested", ViewSet::CHANGES_REQUESTED),
    ("ready_to_merge", ViewSet::READY_TO_MERGE),
    ("already_done", ViewSet::ALREADY_DONE),
];

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let accounts = discover_accounts()?;
    if accounts.is_empty() {
        println!("no gh accounts found");
    }
    for account in accounts {
        println!("== {} ({})", account.host, account.login);
        let client = GithubClient::new(&account.host, token_for(&account.host).await?);
        let viewer = client.viewer().await?;
        let admin_orgs: Vec<(String, usize)> = viewer
            .orgs
            .iter()
            .filter(|org| org.can_admin)
            .map(|org| (org.login.clone(), 1))
            .collect();
        let mut prs = client.fetch_important(CLOSED_WINDOW_DAYS).await?.items;
        let candidates: Vec<String> = prs
            .iter()
            .filter(|pr| is_follow_up_candidate(pr, &viewer.login))
            .map(|pr| pr.id.0.clone())
            .collect();
        let follow_ups = client.review_follow_ups(&candidates, &viewer.login).await?;
        for pr in &mut prs {
            pr.follow_up = follow_ups.get(&pr.id.0).copied();
        }
        println!("follow up candidates: {}", candidates.len());
        let known: HashSet<String> = prs.iter().map(|pr| pr.id.0.clone()).collect();
        let orgs = client
            .fetch_orgs(&admin_orgs, &known, &HashMap::new(), CLOSED_WINDOW_DAYS)
            .await?;
        prs.extend(orgs.fetched.items);
        print_summary(&prs, &viewer.login);
        let approved = prs
            .iter()
            .filter(|pr| pr.has_verdict(VerdictKind::Approved))
            .count();
        println!("approved: {approved}");
        println!("orgs with more pages: {:?}", orgs.orgs_with_more);
        println!("dropped nodes: {}", client.dropped_nodes());
        for pr in &prs {
            println!("{}#{} {}", pr.repo, pr.number, pr.title);
        }
    }
    Ok(())
}

fn print_summary(prs: &[PullRequest], me: &str) {
    let count = |predicate: fn(&PullRequest) -> bool| prs.iter().filter(|pr| predicate(pr)).count();
    println!("total: {}", prs.len());
    println!("requested: {}", count(|pr| pr.involvement.requested));
    println!("assigned: {}", count(|pr| pr.involvement.assigned));
    println!("authored: {}", count(|pr| pr.involvement.authored));
    println!("reviewed: {}", count(|pr| pr.involvement.reviewed));
    let now = Utc::now();
    for (name, view) in VIEWS {
        let in_view = prs
            .iter()
            .filter(|pr| classify(pr, me, now, CLOSED_WINDOW_DAYS).contains(view))
            .count();
        println!("view {name}: {in_view}");
    }
    for pr in prs {
        if classify(pr, me, now, CLOSED_WINDOW_DAYS).contains(ViewSet::RE_REVIEW) {
            println!("re_review {}#{} {:?}", pr.repo, pr.number, reason(pr, me));
        }
    }
}

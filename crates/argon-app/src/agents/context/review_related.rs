use argon_agents::RepoSnapshot;
use argon_core::{
    MAX_CONSUMER_REPOS, RelatedEntry, RelatedRepo, ReviewCfg, is_repo_full_name, related_entries,
};
use chrono::{DateTime, Local, Utc};

use crate::agents::labels;

const FETCH_TIME_FORMAT: &str = "%H:%M";

pub fn review_related_list(
    configured: &[RelatedEntry],
    consumers: &[String],
    own_repo: &str,
) -> Vec<String> {
    let mut repos: Vec<String> = Vec::new();
    let candidates = configured
        .iter()
        .filter_map(|entry| match entry {
            RelatedEntry::Repo(repo) => Some(repo.as_str()),
            RelatedEntry::Local(_) => None,
        })
        .chain(consumers.iter().map(String::as_str));
    for candidate in candidates {
        let candidate = candidate.trim();
        let accepted = is_repo_full_name(candidate)
            && !candidate.eq_ignore_ascii_case(own_repo)
            && !repos
                .iter()
                .any(|repo| repo.eq_ignore_ascii_case(candidate));
        if accepted {
            repos.push(candidate.to_owned());
        }
    }
    repos.truncate(MAX_CONSUMER_REPOS);
    repos
}

pub fn review_related(review: &ReviewCfg, host: &str, repo: &str) -> Vec<String> {
    review_related_list(
        &related_entries(review, host, repo),
        review.consumer_repos(host, repo),
        repo,
    )
}

pub fn pending_related(repos: &[String]) -> Vec<RelatedRepo> {
    repos
        .iter()
        .map(|repo| RelatedRepo {
            repo: repo.clone(),
            path: Some(labels::REVIEW_PATH_PENDING.to_owned()),
            branch: labels::PLAN_BASE_PENDING.to_owned(),
            error: None,
            local: false,
            sha: None,
            fetched_at: None,
        })
        .collect()
}

pub fn fetch_time(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local)
        .format(FETCH_TIME_FORMAT)
        .to_string()
}

pub fn unavailable_related(repo: &str, error: String) -> RelatedRepo {
    RelatedRepo {
        repo: repo.to_owned(),
        path: None,
        branch: labels::PLAN_BASE_PENDING.to_owned(),
        error: Some(error),
        local: false,
        sha: None,
        fetched_at: None,
    }
}

pub fn snapshot_related(repo: &str, snapshot: &RepoSnapshot) -> RelatedRepo {
    RelatedRepo {
        repo: repo.to_owned(),
        path: Some(snapshot.path.display().to_string()),
        branch: snapshot.branch.clone(),
        error: None,
        local: false,
        sha: Some(snapshot.sha.clone()),
        fetched_at: Some(fetch_time(snapshot.fetched_at)),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn repos(items: &[&str]) -> Vec<RelatedEntry> {
        items
            .iter()
            .map(|item| RelatedEntry::Repo((*item).to_owned()))
            .collect()
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_owned()).collect()
    }

    #[test]
    fn related_come_first_then_consumers_without_repeats_or_the_own_repo() {
        let list = review_related_list(
            &repos(&["acme/web", "Acme/Api"]),
            &strings(&["acme/WEB", "acme/fila", "acme/api", "acme/fila"]),
            "acme/api",
        );
        assert_eq!(list, ["acme/web", "acme/fila"]);
    }

    #[test]
    fn a_local_folder_never_enters_the_review_list() {
        let configured = vec![
            RelatedEntry::Local(std::env::temp_dir()),
            RelatedEntry::Repo("acme/web".into()),
        ];
        assert_eq!(
            review_related_list(&configured, &[], "acme/api"),
            ["acme/web"]
        );
    }

    #[test]
    fn invalid_consumer_names_are_dropped() {
        let list = review_related_list(
            &[],
            &strings(&["acme/ok", "sem-barra", " ", "../x", "a/b/c"]),
            "acme/api",
        );
        assert_eq!(list, ["acme/ok"]);
    }

    #[test]
    fn the_list_is_capped_at_the_consumer_limit() {
        let consumers: Vec<String> = (0..MAX_CONSUMER_REPOS + 10)
            .map(|index| format!("acme/repo-{index}"))
            .collect();
        let list = review_related_list(&repos(&["acme/web"]), &consumers, "acme/api");
        assert_eq!(list.len(), MAX_CONSUMER_REPOS);
        assert_eq!(list[0], "acme/web");
        assert_eq!(list[1], "acme/repo-0");
    }

    #[test]
    fn the_list_reads_both_config_keys_of_the_pr_repo() {
        let mut review = ReviewCfg::default();
        review
            .repo_related
            .insert("github.com/acme/sdk".into(), strings(&["acme/contracts"]));
        review.repo_consumers.insert(
            "github.com/acme/sdk".into(),
            strings(&["acme/api", "acme/contracts"]),
        );
        assert_eq!(
            review_related(&review, "github.com", "acme/sdk"),
            ["acme/contracts", "acme/api"]
        );
        assert!(review_related(&review, "github.com", "acme/api").is_empty());
    }

    #[test]
    fn the_preview_lists_the_repos_with_pending_markers() {
        let pending = pending_related(&strings(&["acme/fila"]));
        assert_eq!(
            pending[0].path.as_deref(),
            Some(labels::REVIEW_PATH_PENDING)
        );
        assert_eq!(pending[0].error, None);
    }

    #[test]
    fn a_snapshot_becomes_a_ready_entry_with_commit_and_time() {
        let at = DateTime::from_timestamp(1_764_684_120, 0).unwrap();
        let snapshot = RepoSnapshot {
            path: PathBuf::from("wt/rel-sha-ef2d37d3a1b2"),
            sha: "ef2d37d3a1b2c3d4e5f60718293a4b5c6d7e8f90".into(),
            branch: "main".into(),
            fetched_at: at,
        };
        let entry = snapshot_related("acme/fila", &snapshot);
        assert_eq!(entry.path.as_deref(), Some("wt/rel-sha-ef2d37d3a1b2"));
        assert_eq!(entry.branch, "main");
        assert_eq!(entry.sha.as_deref(), Some(snapshot.sha.as_str()));
        assert_eq!(entry.fetched_at, Some(fetch_time(at)));
        assert_eq!(entry.error, None);
    }
}

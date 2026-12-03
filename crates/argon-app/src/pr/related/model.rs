use std::collections::{HashMap, HashSet};
use std::fmt::Display;

use argon_core::{PrRef, PullRequest};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum RelatedOrigin {
    Manual,
    Body,
    Cited,
}

#[derive(Clone)]
pub struct RelatedPr {
    pub pr: PullRequest,
    pub origin: RelatedOrigin,
    pub manual: bool,
}

pub enum RelatedState {
    Loading,
    Ready(Vec<RelatedPr>),
    Failed,
}

fn normalized(pr_ref: &PrRef) -> PrRef {
    PrRef::new(&pr_ref.repo, pr_ref.number)
}

fn key_of(pr: &PullRequest) -> PrRef {
    PrRef::new(&pr.repo, pr.number)
}

pub(crate) fn requested_refs(manual: &[PrRef], body: &[PrRef]) -> Vec<PrRef> {
    let mut seen = HashSet::new();
    manual
        .iter()
        .chain(body)
        .map(normalized)
        .filter(|pr_ref| seen.insert(pr_ref.clone()))
        .collect()
}

pub(crate) fn resolved_and_cited<E: Display>(
    resolved: Result<Vec<PullRequest>, E>,
    cited: Result<Vec<PullRequest>, E>,
) -> Result<(Vec<PullRequest>, Vec<PullRequest>), E> {
    let cited = cited.unwrap_or_else(|error| {
        tracing::warn!(%error, "failed to load cross-referencing prs");
        Vec::new()
    });
    Ok((resolved?, cited))
}

pub(crate) fn merge_related(
    own: &PrRef,
    manual: &[PrRef],
    body: &[PrRef],
    resolved: Vec<PullRequest>,
    cited: Vec<PullRequest>,
) -> Vec<RelatedPr> {
    let own = normalized(own);
    let manual: Vec<PrRef> = manual.iter().map(normalized).collect();
    let body: Vec<PrRef> = body.iter().map(normalized).collect();
    let cited_keys: Vec<PrRef> = cited.iter().map(key_of).collect();
    let mut found: HashMap<PrRef, PullRequest> = HashMap::new();
    for pr in resolved.into_iter().chain(cited) {
        found.entry(key_of(&pr)).or_insert(pr);
    }
    let candidates = manual
        .iter()
        .map(|key| (key, RelatedOrigin::Manual))
        .chain(body.iter().map(|key| (key, RelatedOrigin::Body)))
        .chain(cited_keys.iter().map(|key| (key, RelatedOrigin::Cited)));
    let mut related = Vec::new();
    for (key, origin) in candidates {
        if *key == own {
            continue;
        }
        if let Some(pr) = found.remove(key) {
            related.push(RelatedPr {
                pr,
                origin,
                manual: manual.contains(key),
            });
        }
    }
    related
}

#[cfg(test)]
mod tests {
    use argon_core::PrId;
    use argon_core::fixtures;

    use super::*;

    fn own() -> PrRef {
        PrRef::new("acme/widgets", 1)
    }

    fn pr(repo: &str, number: u64) -> PullRequest {
        PullRequest {
            id: PrId(format!("PR_{repo}_{number}")),
            repo: repo.into(),
            number,
            ..fixtures::pr()
        }
    }

    fn rows(related: &[RelatedPr]) -> Vec<(String, u64, RelatedOrigin, bool)> {
        related
            .iter()
            .map(|row| (row.pr.repo.clone(), row.pr.number, row.origin, row.manual))
            .collect()
    }

    #[test]
    fn manual_and_body_collapse_into_one_manual_row() {
        let other = PrRef::new("acme/api", 7);
        let related = merge_related(
            &own(),
            std::slice::from_ref(&other),
            std::slice::from_ref(&other),
            vec![pr("acme/api", 7)],
            Vec::new(),
        );
        assert_eq!(
            rows(&related),
            vec![("acme/api".into(), 7, RelatedOrigin::Manual, true)]
        );
    }

    #[test]
    fn body_wins_over_cited() {
        let related = merge_related(
            &own(),
            &[],
            &[PrRef::new("acme/api", 7)],
            vec![pr("acme/api", 7)],
            vec![pr("acme/api", 7)],
        );
        assert_eq!(
            rows(&related),
            vec![("acme/api".into(), 7, RelatedOrigin::Body, false)]
        );
    }

    #[test]
    fn manual_with_a_cited_copy_keeps_the_manual_label() {
        let related = merge_related(
            &own(),
            &[PrRef::new("acme/api", 7)],
            &[],
            Vec::new(),
            vec![pr("acme/api", 7)],
        );
        assert_eq!(
            rows(&related),
            vec![("acme/api".into(), 7, RelatedOrigin::Manual, true)]
        );
    }

    #[test]
    fn orders_manual_then_body_then_cited() {
        let related = merge_related(
            &own(),
            &[PrRef::new("acme/manual", 1)],
            &[PrRef::new("acme/body", 2), PrRef::new("acme/body", 3)],
            vec![pr("acme/body", 3), pr("acme/body", 2), pr("acme/manual", 1)],
            vec![pr("acme/cited", 4), pr("acme/body", 2)],
        );
        assert_eq!(
            rows(&related),
            vec![
                ("acme/manual".into(), 1, RelatedOrigin::Manual, true),
                ("acme/body".into(), 2, RelatedOrigin::Body, false),
                ("acme/body".into(), 3, RelatedOrigin::Body, false),
                ("acme/cited".into(), 4, RelatedOrigin::Cited, false),
            ]
        );
    }

    #[test]
    fn never_includes_the_own_pr() {
        let related = merge_related(
            &own(),
            &[own()],
            &[own()],
            vec![pr("Acme/Widgets", 1)],
            vec![pr("acme/widgets", 1)],
        );
        assert!(related.is_empty());
    }

    #[test]
    fn matches_repos_ignoring_case() {
        let related = merge_related(
            &own(),
            &[PrRef::new("acme/api", 7)],
            &[PrRef {
                repo: "ACME/Api".into(),
                number: 7,
            }],
            vec![pr("Acme/API", 7)],
            vec![pr("acme/Api", 7)],
        );
        assert_eq!(
            rows(&related),
            vec![("Acme/API".into(), 7, RelatedOrigin::Manual, true)]
        );
    }

    #[test]
    fn drops_references_that_did_not_resolve() {
        let related = merge_related(
            &own(),
            &[PrRef::new("acme/gone", 9)],
            &[PrRef::new("acme/issue", 3)],
            Vec::new(),
            Vec::new(),
        );
        assert!(related.is_empty());
    }

    #[test]
    fn requests_manual_then_body_without_repeats() {
        let requested = requested_refs(
            &[PrRef::new("acme/api", 7), PrRef::new("acme/web", 2)],
            &[
                PrRef {
                    repo: "Acme/API".into(),
                    number: 7,
                },
                PrRef::new("acme/web", 3),
                PrRef::new("acme/web", 3),
            ],
        );
        assert_eq!(
            requested,
            vec![
                PrRef::new("acme/api", 7),
                PrRef::new("acme/web", 2),
                PrRef::new("acme/web", 3),
            ]
        );
    }

    fn numbers(prs: &[PullRequest]) -> Vec<u64> {
        prs.iter().map(|pr| pr.number).collect()
    }

    #[test]
    fn a_failed_cross_reference_lookup_keeps_the_resolved_links() {
        let (resolved, cited) =
            resolved_and_cited::<String>(Ok(vec![pr("acme/api", 7)]), Err("timeout".into()))
                .unwrap();
        assert_eq!(numbers(&resolved), vec![7]);
        assert!(cited.is_empty());
    }

    #[test]
    fn a_failed_reference_lookup_fails_the_whole_load() {
        let outcome =
            resolved_and_cited::<String>(Err("rate limited".into()), Ok(vec![pr("acme/web", 2)]));
        assert_eq!(outcome.err(), Some("rate limited".to_string()));
    }

    #[test]
    fn both_lookups_succeeding_keep_both_lists() {
        let (resolved, cited) =
            resolved_and_cited::<String>(Ok(vec![pr("acme/api", 7)]), Ok(vec![pr("acme/web", 2)]))
                .unwrap();
        assert_eq!(numbers(&resolved), vec![7]);
        assert_eq!(numbers(&cited), vec![2]);
    }
}

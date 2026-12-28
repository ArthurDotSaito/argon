use std::collections::HashSet;

use argon_core::{PrKey, Reason, SubjectKind};

use super::toast::{Channel, ToastSpec, ToastTarget};

const AGGREGATE_ABOVE: usize = 3;
const MAX_TITLE_CHARS: usize = 80;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NeedsYouEntry {
    pub key: PrKey,
    pub kind: SubjectKind,
    pub number: u64,
    pub title: String,
    pub reason: String,
}

impl NeedsYouEntry {
    pub fn new(key: PrKey, kind: SubjectKind, number: u64, title: &str, reason: &Reason) -> Self {
        Self {
            key,
            kind,
            number,
            title: title.to_string(),
            reason: reason_text(reason),
        }
    }
}

#[derive(Default)]
pub struct NeedsYouTracker {
    known: Option<HashSet<PrKey>>,
}

impl NeedsYouTracker {
    pub fn observe(&mut self, current: Vec<NeedsYouEntry>) -> Vec<NeedsYouEntry> {
        let keys = current.iter().map(|entry| entry.key.clone()).collect();
        let Some(previous) = self.known.replace(keys) else {
            return Vec::new();
        };
        current
            .into_iter()
            .filter(|entry| !previous.contains(&entry.key))
            .collect()
    }
}

pub fn toasts(entered: Vec<NeedsYouEntry>) -> Vec<ToastSpec> {
    if entered.len() > AGGREGATE_ABOVE {
        return vec![ToastSpec {
            channel: Channel::NeedsYou,
            body: format!("{} itens precisam de você", entered.len()),
            target: ToastTarget::NeedsYou,
        }];
    }
    entered
        .into_iter()
        .map(|entry| ToastSpec {
            channel: Channel::NeedsYou,
            body: format!(
                "#{} {} — {}",
                entry.number,
                shorten(&entry.title),
                entry.reason
            ),
            target: match entry.kind {
                SubjectKind::Pr => ToastTarget::Pr(entry.key),
                SubjectKind::Issue => ToastTarget::Issue(entry.key),
            },
        })
        .collect()
}

fn shorten(title: &str) -> String {
    let mut chars = title.trim().chars();
    let head: String = chars.by_ref().take(MAX_TITLE_CHARS).collect();
    if chars.next().is_none() {
        return head;
    }
    format!("{}…", head.trim_end())
}

fn reason_text(reason: &Reason) -> String {
    match reason {
        Reason::ReviewRequestedBy(login) => format!("{login} pediu sua review"),
        Reason::ReviewRequestedAgainBy(login) => format!("{login} pediu nova review"),
        Reason::MentionedAfterReviewBy(login) => format!("{login} mencionou você após a review"),
        Reason::FixedAfterReviewBy(login) => format!("{login} corrigiu e comentou"),
        Reason::AssignedBy(_) => "atribuído a você".to_string(),
        Reason::ChangesRequestedBy(login) => format!("{login} pediu mudanças"),
        Reason::WaitingOn(_) => "aguardando review".to_string(),
        Reason::ReadyToMerge => "pronto para merge".to_string(),
        Reason::ApprovedByYouWaitingAuthor => "você aprovou, aguardando o autor".to_string(),
        Reason::CiFailed => "CI falhou".to_string(),
        Reason::Conflict => "conflito com a base".to_string(),
        Reason::IssueAssigned => "atribuída a você".to_string(),
        Reason::Mentioned => "te mencionaram".to_string(),
        Reason::IssueAuthored => "você abriu".to_string(),
        Reason::Participating => "você comentou".to_string(),
        Reason::NewInOrg(org) => format!("nova em {org}, sem responsável"),
        Reason::ClosedBy(number) => format!("fechada por #{number}"),
        Reason::Tracking => "atualizado".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str, number: u64, title: &str) -> NeedsYouEntry {
        NeedsYouEntry::new(
            PrKey::new("github.com", id),
            SubjectKind::Pr,
            number,
            title,
            &Reason::ReviewRequestedBy("ana".to_string()),
        )
    }

    #[test]
    fn re_review_reasons_say_what_the_author_did() {
        let cases = [
            (
                Reason::ReviewRequestedAgainBy("ana".into()),
                "ana pediu nova review",
            ),
            (
                Reason::MentionedAfterReviewBy("ana".into()),
                "ana mencionou você após a review",
            ),
            (
                Reason::FixedAfterReviewBy("ana".into()),
                "ana corrigiu e comentou",
            ),
        ];
        for (reason, expected) in cases {
            assert_eq!(reason_text(&reason), expected);
        }
    }

    fn issue_entry(id: &str, number: u64, title: &str, reason: &Reason) -> NeedsYouEntry {
        NeedsYouEntry::new(
            PrKey::new("github.com", id),
            SubjectKind::Issue,
            number,
            title,
            reason,
        )
    }

    #[test]
    fn first_observation_only_sets_the_baseline() {
        let mut tracker = NeedsYouTracker::default();
        assert!(tracker.observe(vec![entry("a", 1, "x")]).is_empty());
    }

    #[test]
    fn only_entries_that_entered_are_reported() {
        let mut tracker = NeedsYouTracker::default();
        tracker.observe(vec![entry("a", 1, "x"), entry("b", 2, "y")]);
        let entered = tracker.observe(vec![entry("b", 2, "y"), entry("c", 3, "z")]);
        assert_eq!(entered, vec![entry("c", 3, "z")]);
    }

    #[test]
    fn an_entry_that_left_and_returned_is_reported_again() {
        let mut tracker = NeedsYouTracker::default();
        tracker.observe(vec![entry("a", 1, "x")]);
        assert!(tracker.observe(vec![]).is_empty());
        assert_eq!(
            tracker.observe(vec![entry("a", 1, "x")]),
            vec![entry("a", 1, "x")]
        );
    }

    #[test]
    fn up_to_three_entries_get_one_toast_each() {
        let specs = toasts(vec![entry("a", 1, "Fix login"), entry("b", 2, "Add cache")]);
        let bodies: Vec<_> = specs.iter().map(|spec| spec.body.as_str()).collect();
        assert_eq!(
            bodies,
            [
                "#1 Fix login — ana pediu sua review",
                "#2 Add cache — ana pediu sua review"
            ]
        );
        assert_eq!(
            specs[0].target,
            ToastTarget::Pr(PrKey::new("github.com", "a"))
        );
    }

    #[test]
    fn more_than_three_entries_collapse_into_one_toast() {
        let entered = (1..=4).map(|n| entry(&n.to_string(), n, "t")).collect();
        let specs = toasts(entered);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].body, "4 itens precisam de você");
        assert_eq!(specs[0].target, ToastTarget::NeedsYou);
    }

    #[test]
    fn long_titles_are_shortened() {
        let title = "x".repeat(200);
        let specs = toasts(vec![entry("a", 7, &title)]);
        assert!(
            specs[0]
                .body
                .starts_with(&format!("#7 {}…", "x".repeat(80)))
        );
    }

    #[test]
    fn an_issue_that_entered_gets_an_issue_toast_with_its_reason() {
        let mut tracker = NeedsYouTracker::default();
        tracker.observe(vec![entry("a", 1, "x")]);
        let entered = tracker.observe(vec![
            entry("a", 1, "x"),
            issue_entry("i", 9, "Crash on save", &Reason::IssueAssigned),
        ]);
        let specs = toasts(entered);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].body, "#9 Crash on save — atribuída a você");
        assert_eq!(
            specs[0].target,
            ToastTarget::Issue(PrKey::new("github.com", "i"))
        );
    }

    #[test]
    fn a_mentioned_issue_uses_the_mention_text() {
        let specs = toasts(vec![issue_entry("i", 3, "Docs", &Reason::Mentioned)]);
        assert_eq!(specs[0].body, "#3 Docs — te mencionaram");
    }

    #[test]
    fn an_issue_already_known_is_not_reported_again() {
        let mut tracker = NeedsYouTracker::default();
        let issue = || issue_entry("i", 9, "Crash on save", &Reason::IssueAssigned);
        tracker.observe(vec![issue()]);
        assert!(tracker.observe(vec![issue()]).is_empty());
    }

    #[test]
    fn mixed_entries_collapse_into_the_neutral_aggregate() {
        let mut entered: Vec<_> = (1..=3).map(|n| entry(&n.to_string(), n, "t")).collect();
        entered.push(issue_entry("i", 9, "t", &Reason::Mentioned));
        let specs = toasts(entered);
        assert_eq!(specs.len(), 1);
        assert_eq!(specs[0].body, "4 itens precisam de você");
    }
}

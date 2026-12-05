use std::collections::{HashMap, HashSet};

use argon_agents::defaults::agent_defaults;
use argon_core::{PrKey, SessionKind};
use argon_store::{SessionRow, SessionStatus, Store};
use chrono::{DateTime, Utc};
use gpui_kit::{App, AppContext as _, Context, Entity, Global, SharedString, Subscription, Task};

use super::card_status::{CardStatus, SessionFilter, card_status};
use super::finding_set::SeverityCounts;
use super::sessions::{AgentSessions, AgentsEvent};
use super::sessions_list::{SessionCard, subject_number};
use super::thread_model::{SessionInfo, ThreadModel};
use crate::services::{AppServices, flatten};

struct HistoryRow {
    row: SessionRow,
    members: Vec<PrKey>,
    counts: SeverityCounts,
    worktree_present: bool,
}

fn load_rows(store: &mut Store) -> argon_store::Result<Vec<HistoryRow>> {
    let mut all_members = store.all_session_members()?;
    let mut rows = Vec::new();
    for row in store.sessions()? {
        let findings = store.findings(&row.id)?;
        let counts = SeverityCounts::tally(
            findings
                .iter()
                .map(|stored| (&stored.finding, stored.state)),
        );
        let members = all_members.remove(&row.id).unwrap_or_default();
        let worktree_present = row
            .worktree_path
            .as_deref()
            .is_some_and(std::path::Path::exists);
        rows.push(HistoryRow {
            row,
            members,
            counts,
            worktree_present,
        });
    }
    Ok(rows)
}

pub(super) fn session_info(row: &SessionRow, worktree_present: bool, cx: &App) -> SessionInfo {
    SessionInfo {
        session_id: row.id.clone(),
        pr: row.pr.clone(),
        kind: row.kind,
        number: subject_number(&row.pr, row.kind, cx),
        agent_label: agent_defaults(row.agent).label,
        model: row.model.clone(),
        model_label: row.model_label.clone().unwrap_or_else(|| row.model.clone()),
        worktree: row.worktree_path.clone().filter(|_| worktree_present),
        created_at: row.created_at,
        ended_at: Some(row.updated_at),
        resumable: agent_defaults(row.agent).load_session
            && row.acp_session_id.is_some()
            && row.status != SessionStatus::Archived,
        failure_reason: row.failure_reason.clone(),
        head_oid: None,
    }
}

fn involves<'a>(subject: &PrKey, members: impl IntoIterator<Item = &'a PrKey>, pr: &PrKey) -> bool {
    subject == pr || members.into_iter().any(|member| member == pr)
}

fn history_for_pr<'a>(
    history: &'a [HistoryRow],
    live: &'a HashSet<String>,
    pr: &'a PrKey,
) -> impl Iterator<Item = &'a HistoryRow> {
    history.iter().filter(move |history| {
        !live.contains(&history.row.id) && keeps_history_row(&history.row, &history.members, pr)
    })
}

fn keeps_history_row(row: &SessionRow, members: &[PrKey], pr: &PrKey) -> bool {
    involves(&row.pr, members, pr) && row.kind != SessionKind::Plan && !row.is_archived()
}

fn belongs_to_subject(
    pr: &PrKey,
    kind: SessionKind,
    archived: bool,
    subject: &PrKey,
    kinds: &[SessionKind],
) -> bool {
    pr == subject && kinds.contains(&kind) && !archived
}

fn newest_first(cards: &mut [SessionCard]) {
    cards.sort_by_key(|card| std::cmp::Reverse(card.created_at));
}

pub(crate) fn chip_order(cards: &mut [SessionCard]) {
    cards.sort_by_key(|card| (!card.status.is_active(), std::cmp::Reverse(card.created_at)));
}

struct SessionCatalogHandle(Entity<SessionCatalog>);

impl Global for SessionCatalogHandle {}

pub struct SessionCatalog {
    sessions: Entity<AgentSessions>,
    history: Vec<HistoryRow>,
    loaded: bool,
    historical: HashMap<String, Entity<ThreadModel>>,
    filter: SessionFilter,
    agents_active: bool,
    history_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl SessionCatalog {
    pub fn init(sessions: Entity<AgentSessions>, cx: &mut App) {
        if Self::global(cx).is_some() {
            return;
        }
        let catalog = cx.new(|cx| Self::new(sessions, cx));
        cx.set_global(SessionCatalogHandle(catalog));
    }

    pub fn global(cx: &App) -> Option<Entity<Self>> {
        cx.try_global::<SessionCatalogHandle>()
            .map(|handle| handle.0.clone())
    }

    fn new(sessions: Entity<AgentSessions>, cx: &mut Context<Self>) -> Self {
        let subscriptions = vec![
            cx.observe(&sessions, |_, _, cx| cx.notify()),
            cx.subscribe(&sessions, |this, _, event: &AgentsEvent, cx| {
                let (AgentsEvent::SessionStarted { session_id, .. }
                | AgentsEvent::SessionArchived { session_id }) = event;
                this.historical.remove(session_id);
                this.reload(cx);
            }),
        ];
        let mut this = Self {
            sessions,
            history: Vec::new(),
            loaded: false,
            historical: HashMap::new(),
            filter: SessionFilter::All,
            agents_active: false,
            history_task: None,
            _subscriptions: subscriptions,
        };
        this.reload(cx);
        this
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some(services) = cx
            .try_global::<AppServices>()
            .map(|global| global.0.clone())
        else {
            return;
        };
        self.history_task = Some(cx.spawn(async move |this, cx| {
            let loaded = flatten(services.store().call(load_rows).await);
            _ = this.update(cx, |this, cx| {
                this.loaded = true;
                match loaded {
                    Ok(rows) => {
                        let previous = std::mem::replace(&mut this.history, rows);
                        this.drop_stale_historical(&previous);
                    }
                    Err(error) => tracing::warn!(%error, "failed to load agent sessions"),
                }
                cx.notify();
            });
        }));
    }

    fn drop_stale_historical(&mut self, previous: &[HistoryRow]) {
        let current = &self.history;
        self.historical.retain(|id, _| {
            let before = previous.iter().find(|history| history.row.id == *id);
            let after = current.iter().find(|history| history.row.id == *id);
            match (before, after) {
                (Some(before), Some(after)) => {
                    before.row.status == after.row.status
                        && before.worktree_present == after.worktree_present
                        && before.row.failure_reason == after.row.failure_reason
                }
                _ => false,
            }
        });
    }

    pub fn cards(&self, now: DateTime<Utc>, cx: &App) -> Vec<SessionCard> {
        let mut cards = Vec::new();
        let mut live = HashSet::new();
        for thread in self.sessions.read(cx).threads() {
            let thread = thread.read(cx);
            live.insert(thread.info().session_id.clone());
            cards.push(SessionCard::from_thread(thread, now));
        }
        for history in &self.history {
            if !live.contains(&history.row.id) {
                cards.push(SessionCard::from_row(
                    &history.row,
                    history.counts,
                    history.worktree_present,
                    cx,
                ));
            }
        }
        cards
    }

    pub fn open_for_pr(&self, pr: &PrKey, now: DateTime<Utc>, cx: &App) -> Vec<SessionCard> {
        let mut cards = Vec::new();
        let mut live = HashSet::new();
        for thread in self.sessions.read(cx).threads() {
            let thread = thread.read(cx);
            live.insert(thread.info().session_id.clone());
            let info = thread.info();
            let members = thread.members();
            if involves(&info.pr, members.iter().map(|member| &member.pr), pr)
                && info.kind != SessionKind::Plan
                && thread.card_status() != CardStatus::Archived
            {
                let mut card = SessionCard::from_thread(thread, now);
                card.joint = !members.is_empty();
                cards.push(card);
            }
        }
        for history in history_for_pr(&self.history, &live, pr) {
            let mut card =
                SessionCard::from_row(&history.row, history.counts, history.worktree_present, cx);
            card.joint = !history.members.is_empty();
            cards.push(card);
        }
        chip_order(&mut cards);
        cards
    }

    pub fn subject_sessions(
        &self,
        subject: &PrKey,
        kinds: &[SessionKind],
        now: DateTime<Utc>,
        cx: &App,
    ) -> Vec<SessionCard> {
        let mut cards = Vec::new();
        let mut live = HashSet::new();
        for thread in self.sessions.read(cx).threads() {
            let thread = thread.read(cx);
            let info = thread.info();
            live.insert(info.session_id.clone());
            let archived = thread.card_status() == CardStatus::Archived;
            if belongs_to_subject(&info.pr, info.kind, archived, subject, kinds) {
                cards.push(SessionCard::from_thread(thread, now));
            }
        }
        for history in &self.history {
            let row = &history.row;
            if !live.contains(&row.id)
                && belongs_to_subject(&row.pr, row.kind, row.is_archived(), subject, kinds)
            {
                cards.push(SessionCard::from_row(
                    row,
                    history.counts,
                    history.worktree_present,
                    cx,
                ));
            }
        }
        newest_first(&mut cards);
        cards
    }

    pub fn counts(&self, cx: &App) -> [usize; SessionFilter::ALL.len()] {
        let mut counts = [0; SessionFilter::ALL.len()];
        let mut tally = |status: CardStatus| {
            for (slot, filter) in counts.iter_mut().zip(SessionFilter::ALL) {
                *slot += usize::from(status.matches(filter));
            }
        };
        let mut live = HashSet::new();
        for thread in self.sessions.read(cx).threads() {
            let thread = thread.read(cx);
            live.insert(thread.info().session_id.clone());
            tally(thread.card_status());
        }
        for history in &self.history {
            if !live.contains(&history.row.id) {
                tally(card_status(history.row.status, false, 0));
            }
        }
        counts
    }

    pub fn tab_title(&self, session_id: &str, cx: &App) -> Option<SharedString> {
        let (number, agent_label) = match self.sessions.read(cx).thread(session_id) {
            Some(live) => {
                let info = live.read(cx).info();
                (info.number, info.agent_label)
            }
            None => {
                let history = self
                    .history
                    .iter()
                    .find(|history| history.row.id == session_id)?;
                let info = session_info(&history.row, history.worktree_present, cx);
                (info.number, info.agent_label)
            }
        };
        Some(match number {
            Some(number) => format!("#{number} · {agent_label}").into(),
            None => agent_label.into(),
        })
    }

    pub fn thread(
        &mut self,
        session_id: &str,
        cx: &mut Context<Self>,
    ) -> Option<Entity<ThreadModel>> {
        if let Some(live) = self.sessions.read(cx).thread(session_id) {
            return Some(live);
        }
        if let Some(thread) = self.historical.get(session_id) {
            return Some(thread.clone());
        }
        let history = self
            .history
            .iter()
            .find(|history| history.row.id == session_id)?;
        let info = session_info(&history.row, history.worktree_present, cx);
        let status = history.row.status;
        let thread = cx.new(|cx| ThreadModel::historical(info, status, cx));
        self.historical
            .insert(session_id.to_owned(), thread.clone());
        Some(thread)
    }

    pub fn subject_of(&self, session_id: &str, cx: &App) -> Option<(PrKey, SessionKind)> {
        if let Some(live) = self.sessions.read(cx).thread(session_id) {
            let info = live.read(cx).info();
            return Some((info.pr.clone(), info.kind));
        }
        self.history
            .iter()
            .find(|history| history.row.id == session_id)
            .map(|history| (history.row.pr.clone(), history.row.kind))
    }

    pub fn latest_for(&self, pr: &PrKey, cx: &App) -> Option<String> {
        let live = self
            .sessions
            .read(cx)
            .threads()
            .map(|thread| thread.read(cx))
            .filter(|thread| thread.info().pr == *pr)
            .map(|thread| {
                let info = thread.info();
                (
                    thread.card_status() != CardStatus::Archived,
                    info.created_at,
                    info.session_id.clone(),
                )
            });
        let stored = self
            .history
            .iter()
            .filter(|history| history.row.pr == *pr)
            .map(|history| {
                (
                    history.row.status != SessionStatus::Archived,
                    history.row.created_at,
                    history.row.id.clone(),
                )
            });
        live.chain(stored)
            .max_by_key(|(active, created_at, _)| (*active, *created_at))
            .map(|(_, _, id)| id)
    }

    pub fn is_loaded(&self) -> bool {
        self.loaded
    }

    pub fn filter(&self) -> SessionFilter {
        self.filter
    }

    pub fn set_filter(&mut self, filter: SessionFilter, cx: &mut Context<Self>) {
        if self.filter != filter {
            self.filter = filter;
            cx.notify();
        }
    }

    pub fn agents_active(&self) -> bool {
        self.agents_active
    }

    pub fn set_agents_active(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.agents_active != active {
            self.agents_active = active;
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use argon_core::AgentKind;
    use chrono::TimeZone as _;

    use super::*;
    use crate::agents::session_actions::SessionControls;

    fn at(hour: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(2026, 1, 1, hour, 0, 0).unwrap()
    }

    fn card(id: &str, status: CardStatus, hour: u32) -> SessionCard {
        SessionCard {
            id: id.into(),
            pr: PrKey::new("github.com", "PR_1"),
            kind: SessionKind::Review,
            number: None,
            agent: SharedString::default(),
            model: SharedString::default(),
            status,
            running_subagents: 0,
            counts: SeverityCounts::default(),
            elapsed: SharedString::default(),
            created_at: at(hour),
            note: None,
            joint: false,
            controls: SessionControls {
                id: id.into(),
                status,
                resume: None,
                worktree: None,
            },
        }
    }

    fn row(kind: SessionKind, status: SessionStatus, pr: &str) -> SessionRow {
        SessionRow {
            id: "s1".into(),
            pr: PrKey::new("github.com", pr),
            agent: AgentKind::ClaudeCode,
            model: "default".into(),
            template: "review-padrao".into(),
            status,
            worktree_path: None,
            acp_session_id: None,
            transport: "acp".into(),
            permission_mode: "supervised".into(),
            nonce: String::new(),
            allowed_files: Vec::new(),
            created_at: at(8),
            updated_at: at(9),
            model_label: None,
            failure_reason: None,
            kind,
            base_sha: None,
            related_worktrees: Vec::new(),
            repo: None,
            pr_number: None,
            refresh_project: false,
            local_roots: Vec::new(),
        }
    }

    #[test]
    fn chip_order_puts_active_first_then_newest() {
        let mut cards = vec![
            card("completed", CardStatus::Completed, 10),
            card("running", CardStatus::Running, 8),
            card("awaiting", CardStatus::Awaiting, 9),
            card("failed", CardStatus::Failed, 11),
        ];
        chip_order(&mut cards);
        let ids: Vec<_> = cards.iter().map(|card| card.id.as_str()).collect();
        assert_eq!(ids, ["awaiting", "running", "failed", "completed"]);
    }

    #[test]
    fn subject_sessions_are_listed_newest_first() {
        let mut cards = vec![
            card("old", CardStatus::Running, 8),
            card("new", CardStatus::Completed, 11),
            card("mid", CardStatus::Failed, 9),
        ];
        newest_first(&mut cards);
        let ids: Vec<_> = cards.iter().map(|card| card.id.as_str()).collect();
        assert_eq!(ids, ["new", "mid", "old"]);
    }

    #[test]
    fn subject_owns_its_kinds_and_drops_archived_and_other_subjects() {
        let pr = PrKey::new("github.com", "PR_1");
        let other = PrKey::new("github.com", "PR_2");
        let pr_kinds = [SessionKind::Review, SessionKind::Summary];
        assert!(belongs_to_subject(
            &pr,
            SessionKind::Review,
            false,
            &pr,
            &pr_kinds
        ));
        assert!(belongs_to_subject(
            &pr,
            SessionKind::Summary,
            false,
            &pr,
            &pr_kinds
        ));
        assert!(!belongs_to_subject(
            &pr,
            SessionKind::Plan,
            false,
            &pr,
            &pr_kinds
        ));
        assert!(!belongs_to_subject(
            &pr,
            SessionKind::Review,
            true,
            &pr,
            &pr_kinds
        ));
        assert!(!belongs_to_subject(
            &other,
            SessionKind::Review,
            false,
            &pr,
            &pr_kinds
        ));
        assert!(belongs_to_subject(
            &pr,
            SessionKind::Plan,
            false,
            &pr,
            &[SessionKind::Plan]
        ));
    }

    #[test]
    fn keeps_history_row_filters_plan_archived_and_other_prs() {
        let pr = PrKey::new("github.com", "PR_1");
        assert!(!keeps_history_row(
            &row(SessionKind::Plan, SessionStatus::Completed, "PR_1"),
            &[],
            &pr
        ));
        assert!(!keeps_history_row(
            &row(SessionKind::Review, SessionStatus::Archived, "PR_1"),
            &[],
            &pr
        ));
        let mut pending = row(SessionKind::Summary, SessionStatus::Completed, "PR_1");
        pending.failure_reason = Some(argon_store::ARCHIVE_PENDING.to_owned());
        assert!(!keeps_history_row(&pending, &[], &pr));
        assert!(!keeps_history_row(
            &row(SessionKind::Review, SessionStatus::Completed, "PR_2"),
            &[],
            &pr
        ));
        assert!(keeps_history_row(
            &row(SessionKind::Review, SessionStatus::Completed, "PR_1"),
            &[],
            &pr
        ));
    }

    #[test]
    fn joint_session_reaches_each_member() {
        let origin = PrKey::new("github.com", "PR_1");
        let members = [
            PrKey::new("github.com", "PR_2"),
            PrKey::new("github.com", "PR_3"),
        ];
        let joint = row(SessionKind::Review, SessionStatus::Completed, "PR_1");
        assert!(keeps_history_row(&joint, &members, &origin));
        assert!(keeps_history_row(&joint, &members, &members[1]));
        assert!(!keeps_history_row(
            &joint,
            &members,
            &PrKey::new("github.com", "PR_9")
        ));
    }

    #[test]
    fn session_that_is_subject_and_member_yields_one_card() {
        let origin = PrKey::new("github.com", "PR_1");
        let history = vec![HistoryRow {
            row: row(SessionKind::Review, SessionStatus::Completed, "PR_1"),
            members: vec![origin.clone(), PrKey::new("github.com", "PR_2")],
            counts: SeverityCounts::default(),
            worktree_present: false,
        }];
        let live = HashSet::new();
        assert_eq!(history_for_pr(&history, &live, &origin).count(), 1);
        let member = PrKey::new("github.com", "PR_2");
        assert_eq!(history_for_pr(&history, &live, &member).count(), 1);
        let live: HashSet<String> = ["s1".to_owned()].into();
        assert_eq!(history_for_pr(&history, &live, &origin).count(), 0);
    }
}

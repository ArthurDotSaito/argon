mod ai;
mod body;
mod closing;
mod loading;
mod merge;
mod summary;

use std::collections::HashSet;
use std::rc::Rc;

use argon_core::{ChatLayout, PanelState, PrKey, PullRequest, Reason, RepoKey, ReviewEvent, Side};
use argon_github::{MergeMethod, PrDetail};
use argon_store::PrSummary;
use chrono::{DateTime, Utc};
use gpui_kit::assets::IconName;
use gpui_kit::component::notification::Notification;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{
    App, AppContext as _, Context, Entity, FocusHandle, Focusable, InteractiveElement as _,
    IntoElement, ParentElement as _, Render, SharedString, Styled as _, Subscription, Task, Window,
    div,
};

use super::actions::ActionsTab;
use super::commits::{CommitsEvent, CommitsTab};
use super::conversation::{Conversation, ConversationEvent};
use super::header::{HeaderProps, header};
use super::labels;
use super::properties;
use super::related::{RelatedEvent, RelatedPrs, RelatedState, related_chip};
use super::session_chips::session_chips;
use crate::agents::chat_layout::{self, current_layout};
use crate::agents::{PR_KINDS, SessionCatalog, SubjectAgent, SubjectAgentEvent};
use crate::config_watch::{self, ConfigChanged};
use crate::inbox::InboxModel;
use crate::keymap::PR_VIEW_CONTEXT;
use crate::review::{
    DraftsBus, DraftsChanged, OnCommentApplied, ProjectsChanged, ReviewScope, ReviewTab,
    ReviewTabEvent,
};
use crate::services::{AppServices, Services};
use crate::workspace::Workspace;

pub use body::{
    failure_banner, failure_panel, fallback_header, retry_button, skeleton, tab_button,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PrTab {
    #[default]
    Conversation,
    Commits,
    Actions,
    Review,
    Agent,
}

impl PrTab {
    const BASE: [Self; 4] = [
        Self::Conversation,
        Self::Commits,
        Self::Actions,
        Self::Review,
    ];

    pub fn visible(layout: ChatLayout) -> Vec<Self> {
        let agent = (layout == ChatLayout::PrTab).then_some(Self::Agent);
        Self::BASE.into_iter().chain(agent).collect()
    }

    fn title(self) -> &'static str {
        match self {
            Self::Conversation => labels::TAB_OVERVIEW,
            Self::Commits => labels::TAB_COMMITS,
            Self::Actions => labels::TAB_CHECKS,
            Self::Review => labels::TAB_FILES,
            Self::Agent => labels::TAB_AGENT,
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Conversation => IconName::MessageSquare,
            Self::Commits => IconName::GitCommitHorizontal,
            Self::Actions => IconName::Play,
            Self::Review => IconName::FileDiff,
            Self::Agent => IconName::Bot,
        }
    }
}

fn visible_tab(tab: PrTab, layout: ChatLayout) -> PrTab {
    if PrTab::visible(layout).contains(&tab) {
        tab
    } else {
        PrTab::Conversation
    }
}

enum Load {
    Loading,
    Failed(SharedString),
    Ready,
}

pub enum MergeState {
    Idle,
    Merging,
    Merged,
    Failed(SharedString),
}

impl MergeState {
    pub fn is_busy(&self) -> bool {
        matches!(self, Self::Merging | Self::Merged)
    }
}

pub struct PrView {
    key: PrKey,
    inbox: Entity<InboxModel>,
    tab: PrTab,
    panel: PanelState,
    detail: Option<Rc<PrDetail>>,
    store_pr: Option<Rc<PullRequest>>,
    viewer_login: Option<String>,
    load: Load,
    refreshing: bool,
    epoch: u64,
    applied_epoch: u64,
    seen_updated_at: Option<DateTime<Utc>>,
    merge_method: MergeMethod,
    merge_state: MergeState,
    conversation: Entity<Conversation>,
    related: Entity<RelatedPrs>,
    commits: Entity<CommitsTab>,
    actions: Entity<ActionsTab>,
    review: Entity<ReviewTab>,
    agent: Entity<SubjectAgent>,
    review_finish_open: bool,
    focus_handle: FocusHandle,
    pending_ai_review: bool,
    pending_summarize: bool,
    summary: Option<PrSummary>,
    summary_task: Option<Task<()>>,
    overview_at: Option<DateTime<Utc>>,
    checks_running: bool,
    load_task: Option<Task<()>>,
    merge_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl PrView {
    pub fn new(
        key: PrKey,
        inbox: Entity<InboxModel>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let viewer_login = viewer_login(&key.host, cx);
        let related = cx.new(|_| RelatedPrs::new(key.clone()));
        let conversation = cx.new(|cx| {
            Conversation::new(
                key.clone(),
                viewer_login.clone(),
                related.clone(),
                window,
                cx,
            )
        });
        let commits = cx.new(|cx| CommitsTab::new(window, cx));
        let actions = cx.new(|cx| ActionsTab::new(window, cx));
        let review = cx.new(|cx| ReviewTab::new(window, cx));
        let agent = cx.new(|cx| SubjectAgent::new(key.clone(), &PR_KINDS, cx));
        let drafts = DraftsBus::global(cx);
        let mut subscriptions = vec![
            cx.subscribe_in(
                &conversation,
                window,
                |this, _, event, window, cx| match event {
                    ConversationEvent::Commented => {
                        this.reload(cx);
                        request_sync(cx);
                    }
                    ConversationEvent::CommentConfirmed => request_sync(cx),
                    ConversationEvent::Recheck => this.reload(cx),
                    ConversationEvent::OpenOnGithub => this.open_on_github(cx),
                    ConversationEvent::OpenCommits => this.set_tab(PrTab::Commits, cx),
                    ConversationEvent::OpenChecks => {
                        this.set_tab(PrTab::Actions, cx);
                        this.actions
                            .update(cx, |actions, cx| actions.reopen_failed_log(cx));
                    }
                    ConversationEvent::RerunFailed => {
                        this.set_tab(PrTab::Actions, cx);
                        this.actions
                            .update(cx, |actions, cx| actions.confirm_rerun(window, cx));
                    }
                    ConversationEvent::StartReview => this.start_review(window, cx),
                    ConversationEvent::Reveal { path, line, side } => {
                        this.reveal(path, *line, *side, cx)
                    }
                },
            ),
            cx.observe(&related, |_, _, cx| cx.notify()),
            cx.subscribe_in(&related, window, |_, _, event, window, cx| match event {
                RelatedEvent::WriteFailed => {
                    window.push_notification(Notification::error(labels::RELATED_WRITE_FAILED), cx)
                }
            }),
            cx.observe(&commits, |_, _, cx| cx.notify()),
            cx.subscribe(&commits, |this, _, event, cx| match event {
                CommitsEvent::OpenCommit { oid, headline } => this.set_review_scope(
                    ReviewScope::Commit {
                        oid: oid.clone(),
                        headline: headline.clone(),
                    },
                    cx,
                ),
            }),
            cx.observe(&actions, |this, _, cx| {
                this.sync_checks(cx);
                cx.notify();
            }),
            cx.observe(&review, |this, _, cx| {
                this.sync_review_finish(cx);
                cx.notify();
            }),
            cx.observe(&agent, |_, _, cx| cx.notify()),
            cx.subscribe_in(&agent, window, |this, _, event, window, cx| match event {
                SubjectAgentEvent::Expanded => this.close_review_finish(cx),
                SubjectAgentEvent::Collapsed => this.focus_handle.focus(window, cx),
            }),
            cx.subscribe(&review, |this, _, event, cx| match event {
                ReviewTabEvent::ShowAll => this.set_review_scope(ReviewScope::All, cx),
                ReviewTabEvent::Reload => {
                    this.reload(cx);
                    request_sync(cx);
                }
            }),
            cx.observe(&inbox, |this, _, cx| this.on_inbox_changed(cx)),
            cx.subscribe(&drafts, |this, _, event: &DraftsChanged, cx| {
                if event.pr == this.key {
                    this.reload_summary(cx);
                }
            }),
            cx.subscribe(&drafts, |this, _, _: &ProjectsChanged, cx| {
                this.reload_summary(cx)
            }),
            cx.subscribe(
                &config_watch::entity(cx),
                |this, _, event: &ConfigChanged, cx| {
                    if this.panel != event.0.appearance.pr_panel {
                        this.panel = event.0.appearance.pr_panel;
                        cx.notify();
                    }
                    this.apply_layout(chat_layout::effective(&event.0.chat), cx);
                },
            ),
        ];
        if let Some(catalog) = SessionCatalog::global(cx) {
            subscriptions.push(cx.observe(&catalog, |_, _, cx| cx.notify()));
        }
        if let Some(workspace) = Workspace::global(cx).and_then(|weak| weak.upgrade()) {
            subscriptions.push(cx.observe(&workspace, |_, _, cx| cx.notify()));
        }
        let panel = config_watch::current(cx).appearance.pr_panel;
        let store_pr = inbox.read(cx).pr(&key).cloned().map(Rc::new);
        let seen_updated_at = store_pr.as_ref().map(|pr| pr.updated_at);
        let review_login = viewer_login.clone();
        review.update(cx, |tab, cx| tab.set_viewer_login(review_login, cx));
        let mut this = Self {
            key,
            inbox,
            tab: PrTab::default(),
            panel,
            detail: None,
            store_pr,
            viewer_login,
            load: Load::Loading,
            refreshing: false,
            epoch: 0,
            applied_epoch: 0,
            seen_updated_at,
            merge_method: MergeMethod::Merge,
            merge_state: MergeState::Idle,
            conversation,
            related,
            commits,
            actions,
            review,
            agent,
            review_finish_open: false,
            focus_handle: cx.focus_handle(),
            pending_ai_review: false,
            pending_summarize: false,
            summary: None,
            summary_task: None,
            overview_at: None,
            checks_running: false,
            load_task: None,
            merge_task: None,
            _subscriptions: subscriptions,
        };
        this.reload(cx);
        this.reload_summary(cx);
        this
    }

    pub fn set_tab(&mut self, tab: PrTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            if self.tab == PrTab::Agent {
                self.agent.update(cx, |agent, cx| agent.conceal(cx));
            }
            self.tab = tab;
            self.actions.update(cx, |actions, cx| {
                actions.set_active(tab == PrTab::Actions, cx)
            });
            self.review
                .update(cx, |review, cx| review.set_active(tab == PrTab::Review, cx));
            cx.notify();
        }
    }

    fn select_tab(&mut self, tab: PrTab, window: &mut Window, cx: &mut Context<Self>) {
        let leaving_agent = self.tab == PrTab::Agent && tab != PrTab::Agent;
        self.set_tab(tab, cx);
        if tab == PrTab::Agent {
            self.agent
                .update(cx, |agent, cx| agent.focus_chat(window, cx));
        } else if leaving_agent {
            self.focus_handle.focus(window, cx);
        }
    }

    pub(super) fn visible_tab(&self, cx: &App) -> PrTab {
        visible_tab(self.tab, current_layout(cx))
    }

    pub fn show_session(&mut self, session_id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.reveal_session(session_id, true, window, cx);
    }

    pub fn reveal_session(
        &mut self,
        session_id: &str,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let drawer = current_layout(cx) == ChatLayout::Drawer;
        if drawer {
            self.close_review_finish(cx);
        } else {
            self.set_tab(PrTab::Agent, cx);
        }
        self.agent.update(cx, |agent, cx| {
            agent.select(session_id, cx);
            if drawer {
                agent.open_drawer(cx);
            }
            if focus {
                agent.focus_chat(window, cx);
            }
        });
    }

    pub fn release_session(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let released = self.agent.update(cx, |agent, cx| agent.release(cx));
        self.leave_agent_tab(cx);
        released
    }

    fn leave_agent_tab(&mut self, cx: &mut Context<Self>) {
        if self.tab == PrTab::Agent {
            self.tab = PrTab::Conversation;
            cx.notify();
        }
    }

    fn apply_layout(&mut self, layout: ChatLayout, cx: &mut Context<Self>) {
        let active = self.agent.read(cx).is_active();
        self.agent
            .update(cx, |agent, cx| agent.set_layout(layout, cx));
        match layout {
            ChatLayout::PrTab => {
                if active {
                    self.set_tab(PrTab::Agent, cx);
                }
            }
            ChatLayout::Drawer => {
                self.leave_agent_tab(cx);
                if active {
                    self.close_review_finish(cx);
                    self.agent.update(cx, |agent, cx| agent.open_drawer(cx));
                }
            }
            ChatLayout::Side | ChatLayout::Dock | ChatLayout::Focus => {
                self.leave_agent_tab(cx);
            }
        }
        cx.notify();
    }

    pub fn is_showing_session(&self, session_id: &str, cx: &App) -> bool {
        self.agent.read(cx).is_showing(session_id)
    }

    fn sync_review_finish(&mut self, cx: &mut Context<Self>) {
        let open = self.review.read(cx).is_finish_open();
        if open && !self.review_finish_open {
            self.agent.update(cx, |agent, cx| agent.collapse(cx));
        }
        self.review_finish_open = open;
    }

    fn close_review_finish(&mut self, cx: &mut Context<Self>) {
        if self.review.read(cx).is_finish_open() {
            self.review.update(cx, |review, cx| review.close_finish(cx));
        }
        self.review_finish_open = false;
    }

    pub fn show_related(&mut self, cx: &mut Context<Self>) {
        self.set_tab(PrTab::Conversation, cx);
        self.conversation
            .update(cx, |conversation, cx| conversation.reveal_related(cx));
    }

    fn sync_checks(&mut self, cx: &mut Context<Self>) {
        let (runs, error_line, running) = {
            let actions = self.actions.read(cx);
            (actions.runs(), actions.error_line(), actions.has_running())
        };
        self.conversation.update(cx, |conversation, cx| {
            conversation.set_checks(runs, error_line, cx)
        });
        let finished = self.checks_running && !running;
        self.checks_running = running;
        if finished {
            self.reload(cx);
        }
    }

    pub fn set_review_scope(&mut self, scope: ReviewScope, cx: &mut Context<Self>) {
        self.review.update(cx, |tab, cx| tab.set_scope(scope, cx));
        self.set_tab(PrTab::Review, cx);
    }

    pub fn reveal(&mut self, path: &str, line: u32, side: Side, cx: &mut Context<Self>) {
        self.set_review_scope(ReviewScope::All, cx);
        self.review
            .update(cx, |review, cx| review.reveal(path, line, side, cx));
    }

    pub fn selected_line(&self, cx: &App) -> Option<(String, u32)> {
        self.review.read(cx).selected_line(cx)
    }

    pub fn start_review(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_review_scope(ReviewScope::All, cx);
        self.review
            .update(cx, |review, cx| review.open_finish(window, cx));
    }

    pub fn use_review_comment(
        &mut self,
        body: String,
        verdict: Option<ReviewEvent>,
        on_applied: OnCommentApplied,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.detail.is_none() && matches!(self.load, Load::Failed(_)) {
            window.push_notification(Notification::warning(labels::REVIEW_UNAVAILABLE), cx);
            return;
        }
        self.set_review_scope(ReviewScope::All, cx);
        self.review.update(cx, |review, cx| {
            review.use_comment(body, verdict, on_applied, window, cx)
        });
    }

    pub(super) fn toggle_panel(&mut self, cx: &mut Context<Self>) {
        let next = self.panel.toggled();
        config_watch::update(cx, |config| config.appearance.pr_panel = next);
    }

    pub fn open_on_github(&mut self, _: &mut Context<Self>) {
        let Some(url) = self.pr().map(|pr| pr.url.clone()) else {
            return;
        };
        if let Err(error) = open::that_detached(&url) {
            tracing::warn!(%error, url, "failed to open pr in browser");
        }
    }

    pub fn project_key(&self) -> Option<RepoKey> {
        self.pr()
            .map(|pr| RepoKey::new(pr.host.clone(), pr.repo.clone()))
    }

    fn inbox_reason(&self, cx: &App) -> Option<Reason> {
        self.inbox
            .read(cx)
            .item(&self.key)
            .map(|item| item.reason.clone())
    }
}

fn hides_panel(tab: PrTab) -> bool {
    matches!(tab, PrTab::Review | PrTab::Agent)
}

fn shows_panel(detail_loaded: bool, tab: PrTab, panel: PanelState) -> bool {
    detail_loaded && !hides_panel(tab) && panel == PanelState::Open
}

fn app_services(cx: &App) -> Option<Services> {
    cx.try_global::<AppServices>()
        .map(|global| global.0.clone())
}

fn request_sync(cx: &App) {
    if let Some(services) = app_services(cx) {
        services.sync_now();
    }
}

fn viewer_login(host: &str, cx: &App) -> Option<String> {
    app_services(cx)?
        .accounts()
        .into_iter()
        .find(|account| account.host.eq_ignore_ascii_case(host))
        .map(|account| account.login)
}

impl Focusable for PrView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl Render for PrView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.settle_pending_ai_review(window, cx);
        self.settle_pending_summarize(window, cx);
        let layout = current_layout(cx);
        let tab = self.visible_tab(cx);
        if tab == PrTab::Conversation {
            self.actions
                .update(cx, |actions, _| actions.mark_overview_visible());
        }
        let now = Utc::now();
        let detail = self.detail.clone();
        let store_pr = self.store_pr.clone();
        let pr = detail
            .as_ref()
            .map(|detail| &detail.pr)
            .or(store_pr.as_deref());
        let panel_available = detail.is_some() && !hides_panel(tab);
        let show_panel = shows_panel(detail.is_some(), tab, self.panel);
        let reason = show_panel.then(|| self.inbox_reason(cx)).flatten();
        let viewer = self.viewer_login.clone();
        let (head, panel) = match pr {
            Some(pr) => {
                let props = HeaderProps {
                    pr,
                    detail: detail.as_deref(),
                    closing: self.closing_links(pr, cx),
                    can_merge: self.can_merge(),
                    can_review_with_ai: self.can_review_with_ai(),
                    merge_state: &self.merge_state,
                    refreshing: self.refreshing,
                    now,
                    overview_at: self.overview_at,
                    panel_toggle: panel_available.then_some(self.panel),
                    viewer: viewer.as_deref(),
                };
                let show_review = tab != PrTab::Review;
                let actions = properties::action_buttons(&props, show_review, cx);
                let panel = show_panel.then(|| properties::panel(&props, reason.as_ref(), cx));
                let cards = SessionCatalog::global(cx)
                    .map(|catalog| catalog.read(cx).open_for_pr(&self.key, now, cx))
                    .unwrap_or_default();
                let workspace = Workspace::global(cx).and_then(|workspace| workspace.upgrade());
                let me = cx.entity_id();
                let open: HashSet<String> = cards
                    .iter()
                    .filter(|card| {
                        self.agent.read(cx).is_showing(&card.id)
                            || workspace.as_ref().is_some_and(|workspace| {
                                workspace.read(cx).is_session_open(&card.id, Some(me), cx)
                            })
                    })
                    .map(|card| card.id.clone())
                    .collect();
                let count = match self.related.read(cx).state() {
                    RelatedState::Ready(related) => related.len(),
                    _ => 0,
                };
                let extras = related_chip(count, cx).into_iter().collect();
                let chips = session_chips(&self.key, &cards, &|id| open.contains(id), extras, cx);
                (header(&props, actions, chips, cx), panel)
            }
            None => (body::pr_fallback_header(cx), None),
        };
        let banner = self.error_banner(cx);
        let summary_banner = (tab == PrTab::Conversation)
            .then(|| self.summary_banner(cx))
            .flatten();
        let tab_bar = self.tab_bar(cx);
        let body = self.body(window, cx);
        let (drawer, probe) = if layout == ChatLayout::Drawer {
            self.agent.update(cx, |agent, cx| {
                (agent.drawer(window, cx), Some(agent.height_probe(cx)))
            })
        } else {
            (None, None)
        };
        let theme = cx.theme();
        let main = v_flex()
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(head)
            .children(banner)
            .child(
                div()
                    .flex_none()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(tab_bar),
            )
            .children(summary_banner)
            .child(div().flex_1().min_h_0().child(body))
            .children(drawer)
            .children(probe);
        h_flex()
            .key_context(PR_VIEW_CONTEXT)
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(theme.background)
            .child(main)
            .children(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn panel_shows_only_when_loaded_open_and_outside_review() {
        assert!(shows_panel(true, PrTab::Conversation, PanelState::Open));
        assert!(shows_panel(true, PrTab::Actions, PanelState::Open));
        assert!(!shows_panel(
            true,
            PrTab::Conversation,
            PanelState::Collapsed
        ));
        assert!(!shows_panel(true, PrTab::Review, PanelState::Open));
        assert!(!shows_panel(true, PrTab::Agent, PanelState::Open));
        assert!(!shows_panel(false, PrTab::Conversation, PanelState::Open));
    }

    #[test]
    fn agent_tab_exists_only_in_the_pr_tab_layout() {
        let base = vec![
            PrTab::Conversation,
            PrTab::Commits,
            PrTab::Actions,
            PrTab::Review,
        ];
        for layout in [
            ChatLayout::Side,
            ChatLayout::Dock,
            ChatLayout::Focus,
            ChatLayout::Drawer,
        ] {
            assert_eq!(PrTab::visible(layout), base);
        }
        let mut with_agent = base;
        with_agent.push(PrTab::Agent);
        assert_eq!(PrTab::visible(ChatLayout::PrTab), with_agent);
    }

    #[test]
    fn agent_tab_falls_back_to_the_overview_outside_its_layout() {
        assert_eq!(visible_tab(PrTab::Agent, ChatLayout::PrTab), PrTab::Agent);
        assert_eq!(
            visible_tab(PrTab::Agent, ChatLayout::Drawer),
            PrTab::Conversation
        );
        assert_eq!(visible_tab(PrTab::Review, ChatLayout::Side), PrTab::Review);
    }
}

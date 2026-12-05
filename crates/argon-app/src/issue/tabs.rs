use argon_core::{ChatLayout, SubIssues};
use argon_github::{IssueDetail, SubIssueRow};
use chrono::{DateTime, Utc};
use gpui_kit::assets::IconName;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, h_flex, v_flex};
use gpui_kit::{
    App, ClickEvent, Context, Div, InteractiveElement as _, ParentElement as _, ScrollHandle,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, Window, div,
    prelude::FluentBuilder as _, px,
};

use super::destination::{self, Destination};
use super::header::{IssueStatus, status_style};
use super::issue_view::IssueView;
use super::labels;
use crate::agents::chat_layout::current_layout;
use crate::inbox::{pr_row, repo_ref};
use crate::pr::{self, CONTENT_MAX_WIDTH, labels as pr_labels};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum IssueTab {
    #[default]
    Conversation,
    LinkedPrs,
    SubIssues,
    Agent,
}

impl IssueTab {
    fn id(self) -> &'static str {
        match self {
            Self::Conversation => "issue-tab-conversation",
            Self::LinkedPrs => "issue-tab-linked-prs",
            Self::SubIssues => "issue-tab-sub-issues",
            Self::Agent => "issue-tab-agent",
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Conversation => pr_labels::TAB_CONVERSATION,
            Self::LinkedPrs => labels::TAB_LINKED_PRS,
            Self::SubIssues => labels::TAB_SUB_ISSUES,
            Self::Agent => pr_labels::TAB_AGENT,
        }
    }

    fn icon(self) -> IconName {
        match self {
            Self::Conversation => IconName::MessageSquare,
            Self::LinkedPrs => IconName::GitPullRequest,
            Self::SubIssues => IconName::ListTree,
            Self::Agent => IconName::Bot,
        }
    }
}

fn visible_tabs(layout: ChatLayout, sub_issues: bool) -> Vec<IssueTab> {
    [IssueTab::Conversation, IssueTab::LinkedPrs]
        .into_iter()
        .chain(sub_issues.then_some(IssueTab::SubIssues))
        .chain((layout == ChatLayout::PrTab).then_some(IssueTab::Agent))
        .collect()
}

fn visible_tab(tab: IssueTab, layout: ChatLayout, sub_issues: bool) -> IssueTab {
    if visible_tabs(layout, sub_issues).contains(&tab) {
        tab
    } else {
        IssueTab::Conversation
    }
}

impl IssueView {
    pub(super) fn visible_tab(&self, cx: &App) -> IssueTab {
        visible_tab(
            self.tab,
            current_layout(cx),
            self.sub_issue_progress().is_some(),
        )
    }

    pub(super) fn set_tab(&mut self, tab: IssueTab, cx: &mut Context<Self>) {
        if self.tab != tab {
            if self.tab == IssueTab::Agent {
                self.agent.update(cx, |agent, cx| agent.conceal(cx));
            }
            self.tab = tab;
            cx.notify();
        }
    }

    fn select_tab(&mut self, tab: IssueTab, window: &mut Window, cx: &mut Context<Self>) {
        let leaving_agent = self.tab == IssueTab::Agent && tab != IssueTab::Agent;
        self.set_tab(tab, cx);
        if tab == IssueTab::Agent {
            self.agent
                .update(cx, |agent, cx| agent.focus_chat(window, cx));
        } else if leaving_agent {
            self.focus_handle.focus(window, cx);
        }
    }

    fn sub_issue_progress(&self) -> Option<SubIssues> {
        self.issue()?.sub_issues.filter(|sub| sub.total > 0)
    }

    fn tab_count(&self, tab: IssueTab, cx: &App) -> Option<SharedString> {
        match tab {
            IssueTab::Conversation => self.issue().map(|issue| issue.comments.to_string().into()),
            IssueTab::LinkedPrs => {
                let count = match &self.detail {
                    Some(detail) => detail.linked_prs.len(),
                    None => self.issue()?.linked_prs.len(),
                };
                Some(count.to_string().into())
            }
            IssueTab::SubIssues => self
                .sub_issue_progress()
                .map(|sub| labels::sub_issue_progress(sub).into()),
            IssueTab::Agent => {
                let count = self.agent.read(cx).cards().len();
                (count > 0).then(|| count.to_string().into())
            }
        }
    }

    pub(super) fn tab_bar(&self, cx: &mut Context<Self>) -> Div {
        let selected = self.visible_tab(cx);
        let tabs = visible_tabs(current_layout(cx), self.sub_issue_progress().is_some());
        let items: Vec<Stateful<Div>> = tabs
            .into_iter()
            .map(|tab| {
                pr::tab_button(
                    tab.id(),
                    tab.icon(),
                    tab.title(),
                    self.tab_count(tab, cx),
                    tab == selected,
                    cx,
                )
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.select_tab(tab, window, cx)
                }))
            })
            .collect();
        h_flex().px_2().gap_1().items_end().children(items)
    }

    pub(super) fn linked_prs(
        &self,
        detail: &IssueDetail,
        now: DateTime<Utc>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = cx.theme();
        let inbox = self.inbox.read(cx);
        let list = if detail.linked_prs.is_empty() {
            div()
                .py_6()
                .text_center()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(labels::NO_LINKED_PRS)
        } else {
            list_frame(cx).children(detail.linked_prs.iter().enumerate().map(|(ix, pr)| {
                let item = inbox.item(&pr.key());
                let target = destination::linked_pr(pr, item.is_some());
                let row = pr_row(("issue-linked-pr", ix), pr, item, now, cx).on_click(cx.listener(
                    move |this, _: &ClickEvent, window, cx| this.open(&target, window, cx),
                ));
                separated(ix, cx).child(row)
            }))
        };
        let help = div()
            .text_sm()
            .text_color(theme.muted_foreground)
            .child(labels::LINKED_PRS_HELP);
        scroller("issue-linked-prs-scroll", &self.linked_scroll)
            .child(content(cx).child(help).child(list))
    }

    pub(super) fn sub_issues(&self, detail: &IssueDetail, cx: &mut Context<Self>) -> Stateful<Div> {
        let inbox = self.inbox.read(cx);
        let host = detail.issue.host.as_str();
        let list =
            list_frame(cx).children(detail.sub_issues.iter().enumerate().map(|(ix, sub)| {
                let stored = inbox
                    .items()
                    .iter()
                    .filter_map(|item| item.subject.as_issue());
                let target = destination::sub_issue(host, sub, stored);
                let row = sub_issue_row(ix, sub, cx).on_click(cx.listener(
                    move |this, _: &ClickEvent, window, cx| this.open(&target, window, cx),
                ));
                separated(ix, cx).child(row)
            }));
        scroller("issue-sub-issues-scroll", &self.sub_scroll).child(content(cx).child(list))
    }

    fn open(&self, target: &Destination, window: &mut Window, cx: &mut Context<Self>) {
        destination::open(target, window, cx);
    }
}

fn scroller(id: &'static str, scroll: &ScrollHandle) -> Stateful<Div> {
    div()
        .id(id)
        .size_full()
        .track_scroll(scroll)
        .overflow_y_scroll()
        .vertical_scrollbar(scroll)
}

fn content(cx: &App) -> Div {
    v_flex()
        .w_full()
        .min_w_0()
        .max_w(px(CONTENT_MAX_WIDTH))
        .mx_auto()
        .px_4()
        .py_4()
        .gap_3()
        .text_color(cx.theme().foreground)
}

fn list_frame(cx: &App) -> Div {
    let theme = cx.theme();
    v_flex()
        .w_full()
        .overflow_hidden()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
}

fn separated(ix: usize, cx: &App) -> Div {
    div().w_full().when(ix > 0, |this| {
        this.border_t_1().border_color(cx.theme().border)
    })
}

fn sub_issue_row(ix: usize, sub: &SubIssueRow, cx: &App) -> Stateful<Div> {
    let theme = cx.theme();
    let (icon, color) = status_style(IssueStatus::of(sub.state, None), cx);
    h_flex()
        .id(("issue-sub-issue", ix))
        .w_full()
        .px_3()
        .py_2()
        .gap_2()
        .items_center()
        .cursor_pointer()
        .hover(|style| style.bg(theme.list_hover))
        .child(Icon::new(icon).small().text_color(color))
        .child(
            div()
                .flex_none()
                .font_family(theme.mono_font_family.clone())
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(repo_ref(&sub.repo, sub.number)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_sm()
                .child(sub.title.clone()),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn agent_tab_exists_only_in_the_pr_tab_layout() {
        let base = vec![IssueTab::Conversation, IssueTab::LinkedPrs];
        for layout in [
            ChatLayout::Side,
            ChatLayout::Dock,
            ChatLayout::Focus,
            ChatLayout::Drawer,
        ] {
            assert_eq!(visible_tabs(layout, false), base);
        }
        assert_eq!(
            visible_tabs(ChatLayout::PrTab, true),
            vec![
                IssueTab::Conversation,
                IssueTab::LinkedPrs,
                IssueTab::SubIssues,
                IssueTab::Agent,
            ]
        );
    }

    #[test]
    fn hidden_tabs_fall_back_to_the_conversation() {
        assert_eq!(
            visible_tab(IssueTab::Agent, ChatLayout::PrTab, false),
            IssueTab::Agent
        );
        assert_eq!(
            visible_tab(IssueTab::Agent, ChatLayout::Drawer, false),
            IssueTab::Conversation
        );
        assert_eq!(
            visible_tab(IssueTab::SubIssues, ChatLayout::PrTab, false),
            IssueTab::Conversation
        );
        assert_eq!(
            visible_tab(IssueTab::SubIssues, ChatLayout::Side, true),
            IssueTab::SubIssues
        );
    }
}

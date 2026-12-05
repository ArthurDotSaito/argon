use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex};
use gpui_kit::{
    ClickEvent, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Subscription, WeakEntity, Window,
    div, px,
};

use super::activity::{bar_note, current_tool, now_label};
use super::badges::status_chip;
use super::card_status::CardStatus;
use super::panel_labels as labels;
use super::sessions::AgentSessions;
use super::subject_agent::SubjectAgent;
use super::thread_model::ThreadModel;
use super::tool_title::display_title;

const BAR_HEIGHT: f32 = 34.;

pub struct AgentBar {
    host: WeakEntity<SubjectAgent>,
    session_id: String,
    agent: SharedString,
    fallback: CardStatus,
    expanded: bool,
    model: Option<Entity<ThreadModel>>,
    observation: Option<Subscription>,
}

impl AgentBar {
    pub fn new(host: WeakEntity<SubjectAgent>) -> Self {
        Self {
            host,
            session_id: String::new(),
            agent: SharedString::default(),
            fallback: CardStatus::Completed,
            expanded: false,
            model: None,
            observation: None,
        }
    }

    pub fn track(
        &mut self,
        session_id: &str,
        agent: SharedString,
        status: CardStatus,
        expanded: bool,
        cx: &mut Context<Self>,
    ) {
        let model =
            AgentSessions::global(cx).and_then(|sessions| sessions.read(cx).thread(session_id));
        let changed = self.session_id != session_id
            || self.agent != agent
            || self.fallback != status
            || self.expanded != expanded
            || self.model != model;
        if self.model != model {
            self.observation = model
                .as_ref()
                .map(|model| cx.observe(model, |_, _, cx| cx.notify()));
            self.model = model;
        }
        if changed {
            session_id.clone_into(&mut self.session_id);
            self.agent = agent;
            self.fallback = status;
            self.expanded = expanded;
            cx.notify();
        }
    }

    fn activity(&self, cx: &Context<Self>) -> (CardStatus, String) {
        let Some(model) = &self.model else {
            let now = now_label(self.fallback, None, 0, false);
            return (self.fallback, bar_note(self.fallback, now, 0));
        };
        let model = model.read(cx);
        let transcript = model.transcript();
        let worktree = model.info().worktree.as_deref();
        let tool = current_tool(transcript.items())
            .map(|title| display_title(title, worktree, cfg!(windows)));
        let status = model.card_status();
        let now = now_label(
            status,
            tool.as_deref(),
            transcript.running_subagents(),
            transcript.is_thinking(),
        );
        (status, bar_note(status, now, model.counts().total()))
    }
}

impl Render for AgentBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (status, now) = self.activity(cx);
        let (action, chevron) = if self.expanded {
            (labels::DRAWER_COLLAPSE, IconName::ChevronDown)
        } else {
            (labels::DRAWER_EXPAND, IconName::ChevronUp)
        };
        let toggle = cx.listener(|this, _: &ClickEvent, window, cx| {
            let host = this.host.clone();
            _ = host.update(cx, |host, cx| host.toggle(window, cx));
        });
        let chip = status_chip(status, cx);
        let theme = cx.theme();
        h_flex()
            .id("subject-agent-bar")
            .flex_none()
            .w_full()
            .h(px(BAR_HEIGHT))
            .px_3()
            .gap_2()
            .items_center()
            .border_t_1()
            .border_color(theme.border)
            .bg(theme.background)
            .cursor_pointer()
            .hover(|style| style.bg(theme.list_hover))
            .child(div().flex_none().child(chip))
            .child(
                div()
                    .flex_none()
                    .text_sm()
                    .font_semibold()
                    .text_color(theme.foreground)
                    .child(self.agent.clone()),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(now),
            )
            .child(
                h_flex()
                    .flex_none()
                    .gap_1()
                    .items_center()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(action)
                    .child(Icon::new(chevron).xsmall()),
            )
            .on_click(toggle)
    }
}

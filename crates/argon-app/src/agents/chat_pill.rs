use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{ActiveTheme as _, StyledExt as _, h_flex};
use gpui_kit::{
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    StatefulInteractiveElement as _, Styled as _, Subscription, Window, div,
};

use super::badges::{status_color, status_icon};
use super::panel_labels as labels;
use super::session_tab::SessionTab;
use super::thread_model::ThreadModel;
use crate::workspace::{DockPosition, Workspace};

#[derive(Default)]
pub struct ChatPillView {
    tab: Option<Entity<SessionTab>>,
    dock: Option<DockPosition>,
    model: Option<Entity<ThreadModel>>,
    tab_observation: Option<Subscription>,
    model_observation: Option<Subscription>,
}

impl ChatPillView {
    pub fn track(
        &mut self,
        target: Option<(Entity<SessionTab>, DockPosition)>,
        cx: &mut Context<Self>,
    ) {
        let (tab, dock) = target.unzip();
        if tab == self.tab && dock == self.dock {
            return;
        }
        if tab != self.tab {
            self.tab_observation = tab
                .as_ref()
                .map(|tab| cx.observe(tab, |this, _, cx| this.sync_model(cx)));
            self.tab = tab;
        }
        self.dock = dock;
        self.sync_model(cx);
        cx.notify();
    }

    fn sync_model(&mut self, cx: &mut Context<Self>) {
        let model = self
            .tab
            .as_ref()
            .and_then(|tab| tab.read(cx).thread_model().cloned());
        if model == self.model {
            return;
        }
        self.model_observation = model
            .as_ref()
            .map(|model| cx.observe(model, |_, _, cx| cx.notify()));
        self.model = model;
        cx.notify();
    }
}

impl Render for ChatPillView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (Some(model), Some(dock)) = (self.model.as_ref(), self.dock) else {
            return div().into_any_element();
        };
        let model = model.read(cx);
        let status = model.card_status();
        let running = model.transcript().running_subagents();
        let theme = cx.theme();
        let pill = h_flex()
            .gap_1()
            .items_center()
            .text_xs()
            .font_semibold()
            .text_color(status_color(status, cx))
            .child(status_icon(status, cx))
            .child(labels::chat_pill(status, running));
        div()
            .id("status-chat")
            .cursor_pointer()
            .px_1p5()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.border)
            .hover(|style| style.bg(theme.secondary_hover))
            .tooltip(move |window, cx| {
                Tooltip::new(labels::chat_pill_tooltip(dock.shortcut())).build(window, cx)
            })
            .child(pill)
            .on_click(move |_, window, cx| {
                if let Some(workspace) = Workspace::global(cx) {
                    _ = workspace
                        .update(cx, |workspace, cx| workspace.toggle_dock(dock, window, cx));
                }
            })
            .into_any_element()
    }
}

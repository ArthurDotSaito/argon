use std::time::{Duration, Instant};

use argon_agents::ToolStatus;
use gpui_kit::assets::IconName;
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, Context, IntoElement, ParentElement as _, SharedString,
    StatefulInteractiveElement as _, Styled as _, div, px,
};

use super::tools::{clipped, link, output_block, output_key};
use super::{RADIUS, ThreadView};
use crate::agents::panel_labels::{self as labels, SubagentOutcome};
use crate::agents::tool_title::display_title;
use crate::agents::transcript::ToolItem;

const RUNNING_BORDER_OPACITY: f32 = 0.45;
const RUNNING_BACKGROUND_OPACITY: f32 = 0.07;
const CARD_PADDING_X: f32 = 12.;
const CARD_PADDING_Y: f32 = 8.;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Running,
    Finished(SubagentOutcome),
}

fn phase(status: ToolStatus, stopped: bool, in_turn: bool) -> Phase {
    match status {
        ToolStatus::Completed => Phase::Finished(SubagentOutcome::Completed),
        ToolStatus::Failed => Phase::Finished(SubagentOutcome::Failed),
        ToolStatus::Pending | ToolStatus::InProgress if in_turn && !stopped => Phase::Running,
        ToolStatus::Pending | ToolStatus::InProgress => Phase::Finished(SubagentOutcome::Stopped),
    }
}

fn card_elapsed(tool: &ToolItem, phase: Phase, now: Instant) -> Option<Duration> {
    match phase {
        Phase::Running => tool.elapsed(now),
        Phase::Finished(SubagentOutcome::Stopped) => None,
        Phase::Finished(_) => tool.elapsed(now),
    }
}

impl ThreadView {
    pub(super) fn subagent_card(
        &self,
        row: usize,
        tool: &ToolItem,
        in_turn: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let phase = phase(tool.status, tool.stopped, in_turn);
        let elapsed = card_elapsed(tool, phase, Instant::now());
        let steps = tool.subagent.as_ref().map_or(0, |state| state.steps);
        let worktree = self.model.read(cx).info().worktree.clone();
        let current = tool
            .subagent
            .as_ref()
            .map(|state| display_title(&state.current, worktree.as_deref(), cfg!(windows)))
            .filter(|current| !current.is_empty());
        let key = output_key(&tool.id);
        let expanded = self.is_expanded(&key);
        let toggle = tool.output.is_some().then(|| {
            let label = if expanded {
                labels::HIDE_OUTPUT
            } else {
                labels::SHOW_OUTPUT
            };
            link(
                SharedString::from(format!("tool-toggle-{}", tool.id)),
                label,
                cx,
            )
            .on_click(cx.listener(move |this, _, _, cx| this.toggle(key.clone(), row, cx)))
        });
        let output = tool
            .output
            .as_deref()
            .filter(|_| expanded)
            .map(|output| output_block(&tool.id, clipped(output), &self.chat_style, cx));
        let theme = cx.theme();
        let running = phase == Phase::Running;
        let status_icon = match phase {
            Phase::Running => Spinner::new()
                .icon(Icon::new(IconName::LoaderCircle))
                .xsmall()
                .color(theme.warning)
                .into_any_element(),
            Phase::Finished(SubagentOutcome::Completed) => Icon::new(IconName::Check)
                .xsmall()
                .text_color(theme.success)
                .into_any_element(),
            Phase::Finished(SubagentOutcome::Failed) => Icon::new(IconName::CircleX)
                .xsmall()
                .text_color(theme.danger)
                .into_any_element(),
            Phase::Finished(SubagentOutcome::Stopped) => Icon::new(IconName::Square)
                .xsmall()
                .text_color(theme.muted_foreground)
                .into_any_element(),
        };
        let summary = match phase {
            Phase::Running => labels::subagent_running(elapsed, steps),
            Phase::Finished(outcome) => labels::subagent_finished(outcome, elapsed, steps),
        };
        let now_doing = running.then_some(current).flatten().map(|current| {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().flex_none().child(labels::SUBAGENT_NOW))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(self.chat_style.mono_font_family.clone())
                        .child(current),
                )
        });
        let border = if running {
            theme.warning.opacity(RUNNING_BORDER_OPACITY)
        } else {
            theme.border
        };
        let mut card = v_flex()
            .px(px(CARD_PADDING_X))
            .py(px(CARD_PADDING_Y))
            .gap_1()
            .rounded(px(RADIUS))
            .border_1()
            .border_color(border)
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .text_sm()
                    .child(status_icon)
                    .child(
                        Icon::new(IconName::Bot)
                            .xsmall()
                            .text_color(theme.muted_foreground),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_semibold()
                            .child(tool.title.clone()),
                    )
                    .child(
                        div()
                            .flex_none()
                            .px_1()
                            .rounded(theme.radius)
                            .border_1()
                            .border_color(theme.border)
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(labels::SUBAGENT_TAG),
                    ),
            )
            .child(
                h_flex()
                    .gap_1p5()
                    .items_center()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(div().flex_none().child(summary))
                    .children(now_doing),
            );
        if running {
            card = card.bg(theme.warning.opacity(RUNNING_BACKGROUND_OPACITY));
        }
        v_flex()
            .gap_1()
            .child(card)
            .children(toggle)
            .children(output)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(status: ToolStatus, started: Option<Instant>, finished: Option<Instant>) -> ToolItem {
        ToolItem {
            id: "a1".into(),
            title: "Explore".into(),
            kind: "subagent".into(),
            status,
            output: None,
            started,
            finished,
            subagent: None,
            stopped: false,
        }
    }

    #[test]
    fn unfinished_tools_stop_when_the_turn_is_over() {
        assert_eq!(phase(ToolStatus::InProgress, false, true), Phase::Running);
        assert_eq!(phase(ToolStatus::Pending, false, true), Phase::Running);
        assert_eq!(
            phase(ToolStatus::InProgress, false, false),
            Phase::Finished(SubagentOutcome::Stopped)
        );
        assert_eq!(
            phase(ToolStatus::Completed, false, false),
            Phase::Finished(SubagentOutcome::Completed)
        );
        assert_eq!(
            phase(ToolStatus::Failed, false, true),
            Phase::Finished(SubagentOutcome::Failed)
        );
    }

    #[test]
    fn a_stopped_tool_reads_interrupted_even_in_a_new_turn() {
        assert_eq!(
            phase(ToolStatus::InProgress, true, true),
            Phase::Finished(SubagentOutcome::Stopped)
        );
        assert_eq!(
            phase(ToolStatus::Pending, true, true),
            Phase::Finished(SubagentOutcome::Stopped)
        );
    }

    #[test]
    fn a_stopped_card_never_keeps_counting() {
        let start = Instant::now();
        let stopped = tool(ToolStatus::InProgress, Some(start), None);
        let later = start + Duration::from_secs(90);
        assert_eq!(
            card_elapsed(&stopped, Phase::Finished(SubagentOutcome::Stopped), later),
            None
        );
        assert_eq!(
            card_elapsed(&stopped, Phase::Running, later),
            Some(Duration::from_secs(90))
        );
    }

    #[test]
    fn a_finished_card_keeps_its_recorded_duration() {
        let start = Instant::now();
        let done = tool(
            ToolStatus::Completed,
            Some(start),
            Some(start + Duration::from_secs(12)),
        );
        assert_eq!(
            card_elapsed(
                &done,
                Phase::Finished(SubagentOutcome::Completed),
                start + Duration::from_secs(600)
            ),
            Some(Duration::from_secs(12))
        );
    }
}

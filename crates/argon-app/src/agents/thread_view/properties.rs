use argon_core::{PermissionMode, SessionKind, local_folder_name};
use chrono::Utc;
use gpui_kit::assets::IconName;
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AnyElement, App, Div, InteractiveElement as _, IntoElement as _, ParentElement as _,
    SharedString, Stateful, StatefulInteractiveElement as _, Styled as _, div,
};

use super::ThreadView;
use crate::agents::badges::{severity_pills, status_chip};
use crate::agents::labels::{
    PLAN_MODE_LOCKED, SUMMARIZE, SUMMARY_FULL_ACCESS_HINT, SUMMARY_READ_ONLY_HINT, permission_mode,
    permission_mode_hint,
};
use crate::agents::panel_labels as labels;
use crate::agents::session_actions::controls;
use crate::agents::thread_model::{related_entry_label, snapshot_short_sha};
use crate::bottom::duration_label;
use crate::ui::properties;

impl ThreadView {
    pub(super) fn properties(
        &self,
        reference: SharedString,
        context: Option<Div>,
        cx: &App,
    ) -> Stateful<Div> {
        let model = self.model.read(cx);
        let info = model.info();
        let theme = cx.theme();
        let composer = self.live_composer(cx).map(|composer| composer.read(cx));
        let mode = model.permission_mode();
        let model_value = match composer {
            Some(composer) => div()
                .w_full()
                .child(composer.model_select(cx))
                .into_any_element(),
            None => text(info.model_label.clone()),
        };
        let permission_value = match (composer, mode) {
            (Some(composer), _) => Some(
                div()
                    .w_full()
                    .child(composer.permission_select(cx))
                    .into_any_element(),
            ),
            (None, Some(mode)) => Some(text(permission_mode(mode))),
            (None, None) => None,
        };
        let hint = match info.kind {
            SessionKind::Plan => Some(PLAN_MODE_LOCKED),
            SessionKind::Summary if mode == Some(PermissionMode::FullAccess) => {
                Some(SUMMARY_FULL_ACCESS_HINT)
            }
            SessionKind::Summary => Some(SUMMARY_READ_ONLY_HINT),
            SessionKind::Review => mode.map(permission_mode_hint),
        }
        .map(|hint| properties::row("", note(hint, theme.muted_foreground), cx));
        let turn_hint = (composer.is_some() && model.transcript().in_turn()).then(|| {
            properties::row(
                "",
                note(labels::PERMISSION_MODE_TURN_HINT, theme.warning),
                cx,
            )
        });
        let is_summary = info.kind == SessionKind::Summary;
        let kind = is_summary.then(|| properties::row(labels::PROPERTY_KIND, text(SUMMARIZE), cx));
        let has_context = context.is_some();
        let session = properties::group(cx)
            .when(!has_context, |group| group.border_t_0().pt_0())
            .children(kind)
            .child(properties::row(
                labels::PROPERTY_STATUS,
                status_chip(model.card_status(), cx),
                cx,
            ))
            .child(properties::row(
                labels::PROPERTY_TIME,
                text(duration_label(model.elapsed(Utc::now()))),
                cx,
            ))
            .child(properties::row(
                labels::subject_property(info.kind),
                div()
                    .min_w_0()
                    .truncate()
                    .text_xs()
                    .font_family(theme.mono_font_family.clone())
                    .child(reference),
                cx,
            ));
        let agent = properties::group(cx)
            .child(properties::row(
                labels::PROPERTY_AGENT,
                text(info.agent_label),
                cx,
            ))
            .child(properties::row(labels::PROPERTY_MODEL, model_value, cx))
            .children(
                permission_value
                    .map(|value| properties::row(labels::PROPERTY_PERMISSION, value, cx)),
            )
            .children(hint)
            .children(turn_hint);
        let findings = (!is_summary).then(|| {
            properties::group(cx).child(properties::row(
                labels::PROPERTY_FINDINGS,
                severity_pills(model.counts(), cx),
                cx,
            ))
        });
        let related_row = |items: Vec<AnyElement>| {
            (!items.is_empty()).then(|| {
                properties::row(
                    labels::PROPERTY_RELATED,
                    v_flex()
                        .min_w_0()
                        .gap_0p5()
                        .text_xs()
                        .font_family(theme.mono_font_family.clone())
                        .children(items),
                    cx,
                )
            })
        };
        let read_heading = || {
            h_flex()
                .gap_1p5()
                .items_center()
                .text_xs()
                .font_semibold()
                .text_color(theme.muted_foreground)
                .child(Icon::new(IconName::BookOpen).xsmall())
                .child(labels::READ_GROUP)
        };
        let read = is_summary.then(|| {
            let project = project_state(
                model.project_refreshed(),
                model.project_overview().is_some(),
            );
            let related: Vec<AnyElement> = model
                .related_roots()
                .iter()
                .map(|path| text(related_entry_label(path)))
                .chain(
                    model
                        .local_roots()
                        .iter()
                        .map(|path| text(local_folder_name(path))),
                )
                .collect();
            properties::group(cx)
                .child(read_heading())
                .child(properties::row(labels::PROPERTY_PROJECT, text(project), cx))
                .children(related_row(related))
        });
        let review_read = (info.kind == SessionKind::Review)
            .then(|| {
                let related: Vec<AnyElement> = model
                    .related_roots()
                    .iter()
                    .filter(|path| snapshot_short_sha(path).is_some())
                    .map(|path| text(related_entry_label(path)))
                    .collect();
                related_row(related)
            })
            .flatten()
            .map(|row| properties::group(cx).child(read_heading()).child(row));
        properties::panel(cx)
            .id("agent-session-properties")
            .overflow_y_scroll()
            .children(context)
            .child(session)
            .child(agent)
            .children(findings)
            .children(read)
            .children(review_read)
            .child(div().flex_1())
            .children(self.actions(cx))
    }

    fn actions(&self, cx: &App) -> Option<Div> {
        let session_controls = self.session_controls(cx);
        let notice = self.model.read(cx).notice().cloned().map(|notice| {
            h_flex()
                .gap_1p5()
                .items_start()
                .text_xs()
                .text_color(cx.theme().warning)
                .child(Icon::new(IconName::TriangleAlert).xsmall())
                .child(div().flex_1().min_w_0().child(notice))
        });
        let buttons = controls(&session_controls, "thread", cx);
        (notice.is_some() || buttons.is_some()).then(|| {
            v_flex()
                .flex_none()
                .gap_2()
                .children(notice)
                .children(buttons)
        })
    }
}

fn project_state(refreshed: bool, has_overview: bool) -> &'static str {
    match (refreshed, has_overview) {
        (true, _) => labels::PROJECT_REREAD,
        (false, true) => labels::PROJECT_SAVED,
        (false, false) => labels::PROJECT_NONE,
    }
}

fn text(value: impl Into<SharedString>) -> AnyElement {
    div()
        .min_w_0()
        .truncate()
        .child(value.into())
        .into_any_element()
}

fn note(value: &'static str, color: gpui_kit::Hsla) -> Div {
    div().w_full().text_xs().text_color(color).child(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_project_line_says_how_the_project_was_read() {
        assert_eq!(project_state(true, true), "relido nesta sessão");
        assert_eq!(project_state(true, false), "relido nesta sessão");
        assert_eq!(project_state(false, true), "visão salva");
        assert_eq!(project_state(false, false), "sem visão salva");
    }
}

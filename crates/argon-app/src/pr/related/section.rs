use argon_core::{ChecksState, PrRef, PrState, PullRequest, ReviewDecision};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClickEvent, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};

use super::{RelatedOrigin, RelatedPr, RelatedPrs, RelatedState};
use crate::center::CenterItem;
use crate::pr::conversation::Conversation;
use crate::pr::labels;
use crate::pr::pr_view::{PrTab, PrView};
use crate::ui;
use crate::workspace::Workspace;

const ROW_DIVIDER_OPACITY: f32 = 0.45;
const REPO_MAX_WIDTH: f32 = 220.;

pub(crate) fn origin_label(origin: RelatedOrigin) -> &'static str {
    match origin {
        RelatedOrigin::Manual => labels::RELATED_ORIGIN_MANUAL,
        RelatedOrigin::Body => labels::RELATED_ORIGIN_BODY,
        RelatedOrigin::Cited => labels::RELATED_ORIGIN_CITED,
    }
}

pub(crate) fn state_label(pr: &PullRequest) -> &'static str {
    match pr.state {
        PrState::Open if pr.is_draft => "Draft",
        PrState::Open => "Open",
        PrState::Merged => "Merged",
        PrState::Closed => "Closed",
    }
}

pub(crate) fn related_chip_text(count: usize) -> String {
    format!("{count} relacionados")
}

fn checks_label(checks: Option<ChecksState>) -> Option<&'static str> {
    match checks? {
        ChecksState::Success => Some("CI ok"),
        ChecksState::Failure | ChecksState::Error => Some("CI falhou"),
        ChecksState::Pending => Some("CI rodando"),
    }
}

fn review_label(decision: Option<ReviewDecision>) -> Option<&'static str> {
    match decision? {
        ReviewDecision::Approved => Some("aprovado"),
        ReviewDecision::ChangesRequested => Some("mudanças pedidas"),
        ReviewDecision::ReviewRequired => Some("aguardando review"),
    }
}

fn details(pr: &PullRequest) -> String {
    [
        Some(state_label(pr)),
        checks_label(pr.checks),
        review_label(pr.review_decision),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ")
}

pub fn related_chip(count: usize, cx: &mut Context<PrView>) -> Option<AnyElement> {
    (count > 0).then(|| {
        Button::new("related-chip")
            .label(related_chip_text(count))
            .xsmall()
            .outline()
            .on_click(
                cx.listener(|this, _: &ClickEvent, _, cx| this.set_tab(PrTab::Conversation, cx)),
            )
            .into_any_element()
    })
}

fn open_related(pr: &PullRequest, window: &mut Window, cx: &mut App) {
    let Some(workspace) = Workspace::global(cx) else {
        return;
    };
    let item = CenterItem::Pr(pr.key());
    _ = workspace.update(cx, |workspace, cx| {
        workspace.open_item(item, false, window, cx)
    });
}

fn start_linking(_related: &Entity<RelatedPrs>, _window: &mut Window, _cx: &mut App) {}

pub fn related_section(related: &Entity<RelatedPrs>, cx: &mut Context<Conversation>) -> Div {
    let theme = cx.theme();
    let (count, body): (Option<usize>, Vec<AnyElement>) = match related.read(cx).state() {
        RelatedState::Loading => (None, vec![message(labels::RELATED_LOADING, cx)]),
        RelatedState::Failed => (None, vec![failed(related, cx)]),
        RelatedState::Ready(rows) if rows.is_empty() => {
            (Some(0), vec![message(labels::RELATED_EMPTY, cx)])
        }
        RelatedState::Ready(rows) => (
            Some(rows.len()),
            rows.iter()
                .enumerate()
                .map(|(ix, row)| related_row(ix, row, related, cx))
                .collect(),
        ),
    };
    let link = {
        let related = related.clone();
        Button::new("related-link")
            .label(labels::RELATED_LINK)
            .xsmall()
            .ghost()
            .on_click(move |_: &ClickEvent, window, cx| start_linking(&related, window, cx))
    };
    let header = h_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_2()
        .items_center()
        .text_sm()
        .child(
            div()
                .font_semibold()
                .text_color(theme.foreground)
                .child(labels::RELATED_TITLE),
        )
        .children(count.map(|count| {
            div()
                .text_color(theme.muted_foreground)
                .child(count.to_string())
        }))
        .child(div().flex_1())
        .child(link);
    v_flex()
        .w_full()
        .overflow_hidden()
        .border_1()
        .border_color(theme.border)
        .rounded(theme.radius_lg)
        .child(header)
        .children(body)
}

fn message(text: &'static str, cx: &App) -> AnyElement {
    let theme = cx.theme();
    div()
        .w_full()
        .px_3()
        .py_3()
        .border_t_1()
        .border_color(theme.border.opacity(ROW_DIVIDER_OPACITY))
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(text)
        .into_any_element()
}

fn failed(related: &Entity<RelatedPrs>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let related = related.clone();
    h_flex()
        .w_full()
        .px_3()
        .py_2()
        .gap_2()
        .items_center()
        .border_t_1()
        .border_color(theme.border.opacity(ROW_DIVIDER_OPACITY))
        .text_sm()
        .text_color(theme.muted_foreground)
        .child(labels::RELATED_FAILED)
        .child(
            Button::new("related-retry")
                .label(labels::RETRY)
                .xsmall()
                .on_click(move |_: &ClickEvent, _, cx| {
                    related.update(cx, |related, cx| related.retry(cx))
                }),
        )
        .into_any_element()
}

fn related_row(ix: usize, row: &RelatedPr, related: &Entity<RelatedPrs>, cx: &App) -> AnyElement {
    let theme = cx.theme();
    let pr = &row.pr;
    let open_pr = pr.clone();
    let origin = h_flex()
        .flex_none()
        .px_1p5()
        .rounded(theme.radius)
        .border_1()
        .border_color(if row.manual {
            theme.primary.opacity(0.5)
        } else {
            theme.border
        })
        .text_xs()
        .text_color(if row.manual {
            theme.primary
        } else {
            theme.muted_foreground
        })
        .child(origin_label(row.origin));
    let unlink = row.manual.then(|| {
        let related = related.clone();
        let other = PrRef::new(&pr.repo, pr.number);
        Button::new(("related-unlink", ix))
            .icon(IconName::X)
            .xsmall()
            .ghost()
            .tooltip(labels::RELATED_UNLINK)
            .on_click(move |_: &ClickEvent, _, cx| {
                cx.stop_propagation();
                related.update(cx, |related, cx| related.unlink(&other, cx));
            })
    });
    h_flex()
        .id(("related-row", ix))
        .w_full()
        .px_3()
        .py_2()
        .gap_2p5()
        .items_center()
        .border_t_1()
        .border_color(theme.border.opacity(ROW_DIVIDER_OPACITY))
        .cursor_pointer()
        .hover(|style| style.bg(theme.muted.opacity(0.5)))
        .on_click(move |_: &ClickEvent, window, cx| open_related(&open_pr, window, cx))
        .child(div().flex_none().child(ui::state_icon(pr, cx)))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap_2()
                        .min_w_0()
                        .items_baseline()
                        .text_sm()
                        .child(
                            div()
                                .flex_none()
                                .max_w(px(REPO_MAX_WIDTH))
                                .truncate()
                                .font_family(theme.mono_font_family.clone())
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child(format!("{} #{}", pr.repo, pr.number)),
                        )
                        .child(
                            div()
                                .min_w_0()
                                .truncate()
                                .text_color(theme.foreground)
                                .child(pr.title.clone()),
                        ),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(details(pr)),
                ),
        )
        .child(origin)
        .children(unlink)
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origin_labels_are_portuguese() {
        assert_eq!(origin_label(RelatedOrigin::Manual), "manual");
        assert_eq!(origin_label(RelatedOrigin::Body), "na descrição");
        assert_eq!(origin_label(RelatedOrigin::Cited), "citou este PR");
    }

    #[test]
    fn state_label_distinguishes_draft_from_open() {
        let mut pr = argon_core::fixtures::pr();
        pr.state = PrState::Open;
        pr.is_draft = true;
        assert_eq!(state_label(&pr), "Draft");
        pr.is_draft = false;
        assert_eq!(state_label(&pr), "Open");
        pr.state = PrState::Merged;
        assert_eq!(state_label(&pr), "Merged");
        pr.state = PrState::Closed;
        assert_eq!(state_label(&pr), "Closed");
    }

    #[test]
    fn chip_text_counts() {
        assert_eq!(related_chip_text(3), "3 relacionados");
    }

    #[test]
    fn labels_for_checks_and_reviews() {
        assert_eq!(checks_label(Some(ChecksState::Error)), Some("CI falhou"));
        assert_eq!(checks_label(None), None);
        assert_eq!(
            review_label(Some(ReviewDecision::ReviewRequired)),
            Some("aguardando review")
        );
    }
}

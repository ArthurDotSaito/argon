use std::rc::Rc;
use std::time::Duration;

use argon_core::{ReviewEvent, SessionKind};
use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::{ActiveTheme as _, Icon, Sizable as _, StyledExt as _, h_flex, v_flex};
use gpui_kit::{
    AnyElement, App, ClipboardItem, Context, Hsla, IntoElement, ParentElement as _, SharedString,
    Styled as _, Window, div,
};

use super::ThreadView;
use crate::agents::chat_style::{self, BODY_TEXT};
use crate::agents::panel_labels as labels;
use crate::workspace::Workspace;

const FEEDBACK_DURATION: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum CommentFeedback {
    Copied,
    SentToReview,
}

fn verdict_color(verdict: ReviewEvent, cx: &App) -> Hsla {
    let theme = cx.theme();
    match verdict {
        ReviewEvent::Approve => theme.success,
        ReviewEvent::RequestChanges => theme.danger,
        ReviewEvent::Comment => theme.muted_foreground,
    }
}

fn verdict_chip(verdict: ReviewEvent, cx: &App) -> gpui_kit::Div {
    let color = verdict_color(verdict, cx);
    div()
        .flex_none()
        .px_2()
        .py_0p5()
        .rounded_full()
        .border_1()
        .border_color(color)
        .text_color(color)
        .text_xs()
        .font_semibold()
        .child(labels::verdict(verdict))
}

impl ThreadView {
    pub(super) fn review_comment_card(
        &self,
        ix: usize,
        verdict: Option<ReviewEvent>,
        body: &str,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let feedback = self
            .comment_feedback
            .filter(|(item, _)| *item == ix)
            .map(|(_, feedback)| feedback);
        let is_review = self.model.read(cx).info().kind == SessionKind::Review;
        let use_button = is_review.then(|| {
            let label = if feedback == Some(CommentFeedback::SentToReview) {
                labels::SENT_TO_REVIEW
            } else {
                labels::USE_IN_REVIEW
            };
            let body = body.to_owned();
            Button::new(SharedString::from(format!("review-comment-use-{ix}")))
                .label(label)
                .xsmall()
                .outline()
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.use_comment_in_review(ix, body.clone(), verdict, window, cx)
                }))
        });
        let copy_label = if feedback == Some(CommentFeedback::Copied) {
            labels::COMMENT_COPIED
        } else {
            labels::COPY_COMMENT
        };
        let raw = body.to_owned();
        let copy_button = Button::new(SharedString::from(format!("review-comment-copy-{ix}")))
            .icon(Icon::new(IconName::Copy))
            .label(copy_label)
            .xsmall()
            .primary()
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(raw.clone()));
                this.show_comment_feedback(ix, CommentFeedback::Copied, cx);
            }));
        let chip = verdict.map(|verdict| verdict_chip(verdict, cx));
        let theme = cx.theme();
        let header = h_flex()
            .px_3()
            .py_2()
            .gap_2()
            .items_center()
            .bg(theme.primary.opacity(0.10))
            .border_b_1()
            .border_color(theme.primary)
            .child(
                div()
                    .min_w_0()
                    .text_sm()
                    .font_semibold()
                    .child(labels::REVIEW_COMMENT_TITLE),
            )
            .children(chip)
            .child(div().flex_1())
            .children(use_button)
            .child(copy_button);
        let content = div()
            .px_3p5()
            .py_3()
            .text_size(BODY_TEXT)
            .child(chat_style::markdown(
                SharedString::from(format!("review-comment-body-{ix}")),
                body,
                &self.chat_style,
            ));
        v_flex()
            .rounded(theme.radius)
            .border_1()
            .border_color(theme.primary)
            .overflow_hidden()
            .child(header)
            .child(content)
            .into_any_element()
    }

    pub(super) fn show_comment_feedback(
        &mut self,
        ix: usize,
        feedback: CommentFeedback,
        cx: &mut Context<Self>,
    ) {
        self.comment_feedback = Some((ix, feedback));
        self.comment_feedback_reset = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FEEDBACK_DURATION).await;
            _ = this.update(cx, |this, cx| {
                this.comment_feedback = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    fn use_comment_in_review(
        &mut self,
        ix: usize,
        body: String,
        verdict: Option<ReviewEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(workspace) = Workspace::global(cx) else {
            return;
        };
        let pr = self.model.read(cx).info().pr.clone();
        let view = cx.weak_entity();
        let on_applied: Rc<dyn Fn(&mut App)> = Rc::new(move |cx| {
            _ = view.update(cx, |this, cx| {
                this.show_comment_feedback(ix, CommentFeedback::SentToReview, cx)
            });
        });
        window.defer(cx, move |window, cx| {
            _ = workspace.update(cx, |workspace, cx| {
                workspace.use_review_comment(pr, body, verdict, on_applied, window, cx)
            });
        });
    }
}
